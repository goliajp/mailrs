//! One login guard for every way in: web, IMAP, POP3, ManageSieve, SMTP
//! submission, DAV, credential checks.
//!
//! Failures are counted over four scopes, each a sliding window:
//!
//! | scope | default | lock |
//! |---|---|---|
//! | source + account | 5 in 15 min | 30 min, doubling |
//! | source (IPv4 /32, IPv6 /64) | 5 distinct accounts in 1 h | 1 h, doubling |
//! | account, any source | 5 consecutive in 24 h | additional verification for web login, 24 h maximum |
//! | everything | 100 in 10 min | while the window stays full |
//!
//! Familiar networks bypass only the global throttle. A challenged account
//! can still use its existing app passwords outside a blocked source.
//!
//! The policy is written once against [`Ops`], a handful of key-value
//! primitives, so the in-process [`MemoryLoginGuard`] and a shared-store
//! implementation (the `kevy` feature) make the same decisions. Callers
//! hold an `Arc<dyn LoginGuard>`, ask [`LoginGuard::check`] before looking
//! at the password and report the outcome afterwards; a locked attempt is
//! answered without verifying the password at all.
//!
//! If the configured shared store is unavailable, defer new password logins.

use std::io;
use std::net::IpAddr;

mod decide;
mod guard;
mod policy;
pub mod replay;
mod window;
use decide::is_familiar;
pub use decide::{check, lock_secs, record_failure, record_success};
pub(crate) use decide::{interactive, record_familiar};
pub use guard::{LoginGuard, Verdict};
pub use policy::{Limits, LoginPolicy, ProtocolCheck};

/// The storage primitives the policy needs. Every key carries its own
/// expiry; nothing has to be swept.
pub trait Ops {
    /// Append a failure and return the oldest of the last `limit` timestamps
    /// once that many are present. Refresh the expiry on each append.
    fn recent(&mut self, key: &str, now: u64, limit: u32, ttl: u64) -> io::Result<Option<u64>>;
    /// The number stored at `key`.
    fn get(&mut self, key: &str) -> io::Result<Option<u64>>;
    /// Store `value` at `key`, expiring in `ttl_secs`.
    fn set(&mut self, key: &str, value: u64, ttl_secs: u64) -> io::Result<()>;
    /// Add one to the counter `key`, giving it `ttl_secs` when it is new.
    fn incr(&mut self, key: &str, ttl_secs: u64) -> io::Result<u64>;
    /// The counters' values, 0 for absent ones.
    fn counts(&mut self, keys: &[String]) -> io::Result<Vec<u64>>;
    /// Remove `keys`.
    fn del(&mut self, keys: &[String]) -> io::Result<()>;
    /// One field of the hash `key`.
    fn hget(&mut self, key: &str, field: &str) -> io::Result<Option<u64>>;
    /// Every field of the hash `key`.
    fn hgetall(&mut self, key: &str) -> io::Result<Vec<(String, u64)>>;
    /// Set one field and make the whole hash expire in `ttl_secs`.
    fn hset(&mut self, key: &str, field: &str, value: u64, ttl_secs: u64) -> io::Result<()>;
    /// Remove fields of the hash `key`.
    fn hdel(&mut self, key: &str, fields: &[String]) -> io::Result<()>;
}

/// Buckets per window: the window slides in steps of a tenth of itself.
const BUCKETS: u64 = 10;
/// How long a run of consecutive locks is remembered.
const STRIKE_MEMORY_SECS: u64 = 24 * 3600;

/// The four counted scopes of one attempt.
struct Scopes {
    source_account: String,
    source: String,
    account: String,
    familiar_key: String,
    familiar_field: String,
}

impl Scopes {
    fn of(source: IpAddr, account: &str) -> Self {
        let account = normalize_account(account);
        let source = crate::normalize_ip(source);
        Self {
            source_account: format!("sa:{source}:{account}"),
            source: format!("s:{source}"),
            familiar_key: format!("ag:f:{account}"),
            familiar_field: familiar_prefix(source),
            account: format!("a:{account}"),
        }
    }
}

pub mod contract;
mod memory;
mod names;
mod networks;

pub use memory::{MemoryLoginGuard, MemoryOps};
use names::normalize_account;
pub use names::{familiar_prefix, loggable_account, looks_like_address};

/// Networks an account signed in from in the last few minutes.
fn recent_key(account_scope: &str) -> String {
    format!("ag:r:{account_scope}")
}

fn lock_key(scope: &str) -> String {
    format!("ag:l:{scope}")
}

pub(crate) fn challenge_key(account: &str) -> String {
    lock_key(&format!("a:{}", normalize_account(account)))
}

fn strike_key(scope: &str) -> String {
    format!("ag:k:{scope}")
}

fn bucket_key(scope: &str, index: u64) -> String {
    format!("ag:w:{scope}:{index}")
}

/// Globs matching every key the guard keeps for `account`, from any
/// source: failure windows, strikes, locks, recent and familiar networks.
/// They all expire; a purge of the account removes them sooner.
pub fn account_key_globs(account: &str) -> Vec<String> {
    let a = crate::glob_escape(&normalize_account(account));
    let mut out = vec![
        format!("ag:f:{a}"),
        format!("ag:target:sa:*:{a}"),
        format!("ag:approval:{a}:*"),
        format!("ag:approval-rate:{a}:*"),
    ];
    for scope in [format!("a:{a}"), format!("sa:*:{a}")] {
        out.push(recent_key(&scope));
        out.push(format!("ag:attempts:{scope}"));
        out.push(lock_key(&scope));
        out.push(strike_key(&scope));
        out.push(format!("ag:w:{scope}:*"));
    }
    out
}

/// The recent failures of one scope.
fn attempts_key(scope: &str) -> String {
    format!("ag:attempts:{scope}")
}

/// One source against one account, counted once per source window.
fn target_key(source_account: &str) -> String {
    format!("ag:target:{source_account}")
}

/// Unix seconds.
pub fn unix_now() -> u64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_secs())
        .unwrap_or(0)
}

/// Report a failure to consult the shared guard store.
pub fn store_unavailable(op: &'static str, error: &io::Error) {
    tracing::error!(event = "auth_guard_unavailable", op, error = %error, "login guard store operation failed");
}

/// Storage for a mailbox approval bound to its requesting source and code digest.
pub fn approval_key(account: &str, digest: &str) -> String {
    format!("ag:approval:{}:{digest}", account.to_ascii_lowercase())
}

/// Mailbox-wide delivery quota for one approval-code interval.
pub fn approval_rate_key(account: &str, window: i64) -> String {
    format!("ag:approval-rate:{account}:{window}")
}

/// At most one sign-in approval message per account per cooldown.
pub fn approval_cooldown_key(account: &str) -> String {
    format!("ag:approval-cooldown:{}", account.to_ascii_lowercase())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn memory_ops_meet_the_contract() {
        contract::check_ops(MemoryOps::default, |o, now| {
            o.at(now);
        });
    }

    #[test]
    fn familiar_prefixes() {
        assert_eq!(
            familiar_prefix("203.0.113.77".parse().unwrap()),
            "203.0.113.0/24"
        );
        assert_eq!(
            familiar_prefix("2001:db8:1:2:3::4".parse().unwrap()),
            "2001:db8:1:2::/64"
        );
    }

    #[test]
    fn minutes_round_up() {
        assert_eq!(
            Verdict::Locked {
                retry_after_secs: 61
            }
            .retry_after_minutes(),
            2
        );
        assert_eq!(
            Verdict::Locked {
                retry_after_secs: 1
            }
            .retry_after_minutes(),
            1
        );
    }

    #[test]
    fn overlong_names_are_kept_as_a_hash() {
        let long = format!("{}@x.test", "a".repeat(5000));
        let kept = normalize_account(&long);
        assert!(kept.starts_with('~') && kept.len() == 33, "{kept}");
    }

    #[test]
    fn names_that_are_not_addresses_are_neither_kept_nor_logged() {
        assert!(looks_like_address("Alice@X.test"));
        for not in [
            "hunter2",
            "alice",
            "alice@",
            "@x.test",
            "alice@localhost",
            "a b@x.test",
            "a@x.test.",
            "",
        ] {
            assert!(!looks_like_address(not), "{not}");
        }
        let kept = normalize_account("Tr0ub4dor&3");
        assert!(
            kept.starts_with('~') && !kept.contains("tr0ub4dor"),
            "{kept}"
        );
        assert_eq!(
            normalize_account("Tr0ub4dor&3"),
            kept,
            "the same input, the same key"
        );
        assert_eq!(normalize_account(" Alice@X.test "), "alice@x.test");
        assert_eq!(
            loggable_account("Tr0ub4dor&3"),
            "<11 chars, not an address>"
        );
        assert_eq!(loggable_account("alice@x.test"), "alice@x.test");
    }

    #[tokio::test]
    async fn memory_guard_through_the_trait() {
        let g: std::sync::Arc<dyn LoginGuard> = std::sync::Arc::new(MemoryLoginGuard::default());
        let ip: IpAddr = "192.0.2.1".parse().unwrap();
        for _ in 0..5 {
            assert_eq!(g.check(ip, "a@x.test").await, Verdict::Allowed);
            g.failed(ip, "a@x.test").await;
        }
        assert!(matches!(
            g.check(ip, "a@x.test").await,
            Verdict::Locked { .. }
        ));
    }
}
