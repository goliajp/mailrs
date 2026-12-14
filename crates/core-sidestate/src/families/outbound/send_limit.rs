//! How much one account may send in any 24 hours: messages and recipients,
//! counted when a message is submitted (web, API, JMAP or SMTP), so the
//! sender of the message that would go over hears so at once with the
//! time it may try again. Nothing over the limit is queued.
//!
//!   `mailrs:send-limit:log:{account}`       zset, member `{at}:{rcpts}:{nonce}`,
//!                                            score `at`; one per submitted message
//!   `mailrs:send-limit:override:{account}`  hash {messages, recipients}
//!   `mailrs:send-limit:refused`             zset, member `{account}:{at}:{kind}`,
//!                                            score `at`; refusals of the last 24 hours
//!
//! This is the ceiling of ordinary use. The sender's pause (`pause`) is a
//! separate check for sudden bursts and failures, and holds mail instead.

use std::io;

use kevy_client::Connection;

/// The window both ceilings count over.
pub const WINDOW_SECS: i64 = 86_400;

/// Recipients of one message, on every submission path. SMTP sessions
/// refuse the 101st RCPT with the same number.
pub const MAX_RECIPIENTS_PER_MESSAGE: usize = 100;

const LOG_PREFIX: &str = "mailrs:send-limit:log:";
const OVERRIDE_PREFIX: &str = "mailrs:send-limit:override:";
/// Refusals of every account, for `/api/health` and the ops rule.
pub const REFUSED_KEY: &[u8] = b"mailrs:send-limit:refused";

pub fn log_key(account: &str) -> String {
    format!("{LOG_PREFIX}{}", account.trim().to_ascii_lowercase())
}

pub fn override_key(account: &str) -> String {
    format!("{OVERRIDE_PREFIX}{}", account.trim().to_ascii_lowercase())
}

/// One account's ceilings in any [`WINDOW_SECS`].
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Limits {
    pub messages: u64,
    pub recipients: u64,
}

impl Limits {
    /// Google Workspace's defaults for one user.
    pub const DEFAULT: Self = Self {
        messages: 2000,
        recipients: 10_000,
    };
}

/// Which ceiling a refused message would have passed.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Exceeded {
    Messages,
    Recipients,
}

impl Exceeded {
    pub fn as_str(self) -> &'static str {
        match self {
            Exceeded::Messages => "messages",
            Exceeded::Recipients => "recipients",
        }
    }
}

/// A message the account may not send yet.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Refused {
    pub exceeded: Exceeded,
    pub limits: Limits,
    /// Seconds until enough of the window has passed for this message;
    /// `None` when it can never fit (more recipients than the ceiling).
    pub retry_after: Option<i64>,
}

/// `account`'s ceilings: its own when an administrator set them, else
/// [`Limits::DEFAULT`].
pub fn limits(c: &mut Connection, account: &str) -> io::Result<Limits> {
    let key = override_key(account);
    let read = |c: &mut Connection, field: &[u8]| -> io::Result<Option<u64>> {
        Ok(c.hget(key.as_bytes(), field)?
            .and_then(|v| String::from_utf8(v).ok())
            .and_then(|s| s.trim().parse::<u64>().ok()))
    };
    let messages = read(c, b"messages")?;
    let recipients = read(c, b"recipients")?;
    Ok(Limits {
        messages: messages.unwrap_or(Limits::DEFAULT.messages),
        recipients: recipients.unwrap_or(Limits::DEFAULT.recipients),
    })
}

/// `account`'s own ceilings, or `None` when it has the default.
pub fn override_of(c: &mut Connection, account: &str) -> io::Result<Option<Limits>> {
    let found = c.hgetall(override_key(account).as_bytes())?;
    if found.is_empty() {
        return Ok(None);
    }
    limits(c, account).map(Some)
}

/// Give `account` its own ceilings. Zero is refused: an account that may
/// not send is paused, not limited.
pub fn set_override(c: &mut Connection, account: &str, limits: Limits) -> io::Result<()> {
    if limits.messages == 0 || limits.recipients == 0 {
        return Err(io::Error::new(
            io::ErrorKind::InvalidInput,
            "send limits must be positive",
        ));
    }
    let (m, r) = (limits.messages.to_string(), limits.recipients.to_string());
    c.hset(
        override_key(account).as_bytes(),
        &[(b"messages", m.as_bytes()), (b"recipients", r.as_bytes())],
    )?;
    Ok(())
}

/// Put `account` back on [`Limits::DEFAULT`].
pub fn clear_override(c: &mut Connection, account: &str) -> io::Result<()> {
    c.del(&[override_key(account).as_bytes()])?;
    Ok(())
}

/// One logged message: when, and to how many.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
struct Entry {
    at: i64,
    rcpts: u64,
}

fn parse_entry(member: &[u8]) -> Option<Entry> {
    let s = std::str::from_utf8(member).ok()?;
    let mut parts = s.split(':');
    let at = parts.next()?.parse().ok()?;
    let rcpts = parts.next()?.parse().ok()?;
    Some(Entry { at, rcpts })
}

/// The window's entries, oldest first, after deleting the expired ones.
fn live_entries(c: &mut Connection, key: &str, now: i64) -> io::Result<Vec<(Vec<u8>, Entry)>> {
    let members = c.zrange(key.as_bytes(), 0, -1)?;
    let mut live = Vec::with_capacity(members.len());
    let mut expired: Vec<Vec<u8>> = Vec::new();
    for m in members {
        match parse_entry(&m) {
            Some(e) if e.at > now - WINDOW_SECS => live.push((m, e)),
            _ => expired.push(m),
        }
    }
    if !expired.is_empty() {
        let refs: Vec<&[u8]> = expired.iter().map(Vec::as_slice).collect();
        c.zrem(key.as_bytes(), &refs)?;
    }
    live.sort_by_key(|(_, e)| e.at);
    Ok(live)
}

/// Seconds until `others` (oldest first) have aged out far enough for a
/// message of `rcpts` recipients to fit under `limits`.
fn retry_after(others: &[Entry], rcpts: u64, limits: Limits, now: i64) -> Option<i64> {
    if rcpts > limits.recipients {
        return None;
    }
    let fits = |messages: u64, recipients: u64| {
        messages < limits.messages && recipients + rcpts <= limits.recipients
    };
    let mut messages = others.len() as u64;
    let mut recipients: u64 = others.iter().map(|e| e.rcpts).sum();
    // a refusal always has an entry to wait for; 1 covers a limit lowered
    // since the entries were written
    let mut wait = 1;
    for e in others {
        if fits(messages, recipients) {
            break;
        }
        messages -= 1;
        recipients -= e.rcpts;
        wait = (e.at + WINDOW_SECS - now).max(1);
    }
    Some(wait)
}

/// Count a message of `rcpts` recipients against `account` at `now`, or
/// refuse it without counting.
///
/// The entry is written first and the window read after, so two
/// submissions racing for the last place can both be refused but never
/// both pass. `nonce` keeps two messages of the same second apart.
pub fn reserve(
    c: &mut Connection,
    account: &str,
    rcpts: u64,
    now: i64,
    nonce: &str,
) -> io::Result<Result<(), Refused>> {
    let account = account.trim().to_ascii_lowercase();
    let limits = limits(c, &account)?;
    let key = log_key(&account);
    let own = format!("{now}:{rcpts}:{nonce}");
    c.zadd(key.as_bytes(), &[(now as f64, own.as_bytes())])?;
    let live = live_entries(c, &key, now)?;
    let others: Vec<Entry> = live
        .iter()
        .filter(|(m, _)| m.as_slice() != own.as_bytes())
        .map(|(_, e)| *e)
        .collect();
    let messages = others.len() as u64 + 1;
    let recipients = others.iter().map(|e| e.rcpts).sum::<u64>() + rcpts;
    let exceeded = match (messages > limits.messages, recipients > limits.recipients) {
        (true, _) => Exceeded::Messages,
        (false, true) => Exceeded::Recipients,
        (false, false) => return Ok(Ok(())),
    };
    c.zrem(key.as_bytes(), &[own.as_bytes()])?;
    record_refusal(c, &account, exceeded, now)?;
    Ok(Err(Refused {
        exceeded,
        limits,
        retry_after: retry_after(&others, rcpts, limits, now),
    }))
}

/// What `account` has used in the window ending at `now`.
pub fn used(c: &mut Connection, account: &str, now: i64) -> io::Result<(u64, u64)> {
    let live = live_entries(c, &log_key(account), now)?;
    Ok((live.len() as u64, live.iter().map(|(_, e)| e.rcpts).sum()))
}

fn record_refusal(
    c: &mut Connection,
    account: &str,
    exceeded: Exceeded,
    now: i64,
) -> io::Result<()> {
    // the account first, so the account purge finds its members
    let member = format!("{account}:{now}:{}", exceeded.as_str());
    c.zadd(REFUSED_KEY, &[(now as f64, member.as_bytes())])?;
    Ok(())
}

/// Refusals of the last 24 hours: how many, and the accounts refused,
/// sorted. Older entries are deleted on the way.
pub fn refused_recently(c: &mut Connection, now: i64) -> io::Result<(u64, Vec<String>)> {
    let members = c.zrange(REFUSED_KEY, 0, -1)?;
    let mut count = 0;
    let mut accounts: Vec<String> = Vec::new();
    let mut expired: Vec<Vec<u8>> = Vec::new();
    for m in members {
        let parsed = std::str::from_utf8(&m).ok().and_then(|s| {
            let (rest, _kind) = s.rsplit_once(':')?;
            let (account, at) = rest.rsplit_once(':')?;
            Some((at.parse::<i64>().ok()?, account.to_string()))
        });
        match parsed {
            Some((at, account)) if at > now - WINDOW_SECS => {
                count += 1;
                if !accounts.contains(&account) {
                    accounts.push(account);
                }
            }
            _ => expired.push(m),
        }
    }
    if !expired.is_empty() {
        let refs: Vec<&[u8]> = expired.iter().map(Vec::as_slice).collect();
        c.zrem(REFUSED_KEY, &refs)?;
    }
    accounts.sort();
    Ok((count, accounts))
}

/// What `/api/health` reports: `{refused_24h, accounts}`, the refusals
/// of the last 24 hours and the accounts they were for.
pub fn health(c: &mut Connection, now: i64) -> io::Result<serde_json::Value> {
    let (refused, accounts) = refused_recently(c, now)?;
    Ok(serde_json::json!({ "refused_24h": refused, "accounts": accounts }))
}

#[cfg(test)]
#[path = "send_limit_tests.rs"]
mod tests;
