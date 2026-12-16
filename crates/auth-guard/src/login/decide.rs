//! The policy's decisions: whether an attempt may go on, and what a
//! failure or a success changes.

use std::io;
use std::net::IpAddr;

use super::window::{GLOBAL, bucket_width, count_failure, window_count};
use super::{
    Limits, LoginPolicy, Ops, STRIKE_MEMORY_SECS, Scopes, Verdict, attempts_key, lock_key,
    loggable_account, networks, strike_key, target_key,
};
use crate::alerts::{self, Alert, Fact, Kind};
use crate::events::EventOps;

/// Lock duration after `strikes` earlier locks within a day.
pub fn lock_secs(limits: &Limits, strikes: u32) -> u64 {
    crate::lockout_duration(limits.base_lock_secs, strikes, 2.0, limits.max_lock_secs)
}

/// The policy's answer before credentials are verified.
pub fn check<O: Ops + EventOps>(
    ops: &mut O,
    policy: &LoginPolicy,
    source: IpAddr,
    account: &str,
    now: u64,
) -> io::Result<Verdict> {
    let (verdict, challenge) = interactive(ops, policy, source, account, now)?;
    Ok(if verdict == Verdict::Allowed && challenge > 0 {
        locked(challenge)
    } else {
        verdict
    })
}

pub(crate) fn interactive<O: Ops + EventOps>(
    ops: &mut O,
    policy: &LoginPolicy,
    source: IpAddr,
    account: &str,
    now: u64,
) -> io::Result<(Verdict, u64)> {
    let s = Scopes::of(source, account);
    let src = lock_left(ops, &s.source, now)?.unwrap_or(0);
    let pair = lock_left(ops, &s.source_account, now)?.unwrap_or(0);
    if src.max(pair) > 0 {
        return Ok((locked(src.max(pair)), 0));
    }
    if !is_familiar(ops, policy, &s, now)?
        && window_count(ops, GLOBAL, policy.global_window_secs, now)?
            >= u64::from(policy.global_max_failures)
        && ops.len(&attempts_key(&s.source))? > 0
    {
        return Ok((locked(bucket_width(policy.global_window_secs)), 0));
    }
    Ok((
        Verdict::Allowed,
        lock_left(ops, &s.account, now)?.unwrap_or(0),
    ))
}

/// Seconds left on `scope`'s lock. A lock stores when it ends, so the
/// caller's clock decides, not the store's.
fn lock_left<O: Ops>(ops: &mut O, scope: &str, now: u64) -> io::Result<Option<u64>> {
    Ok(ops
        .get(&lock_key(scope))?
        .filter(|until| *until > now)
        .map(|until| until - now))
}

fn locked(secs: u64) -> Verdict {
    Verdict::Locked {
        retry_after_secs: secs.max(1),
    }
}

pub(super) fn is_familiar<O: Ops>(
    ops: &mut O,
    policy: &LoginPolicy,
    s: &Scopes,
    now: u64,
) -> io::Result<bool> {
    Ok(ops
        .hget(&s.familiar_key, &s.familiar_field)?
        .is_some_and(|seen| seen.saturating_add(policy.familiar_secs) > now))
}

/// Record a failed attempt in all four scopes, locking any that crossed
/// its threshold.
pub fn record_failure<O: Ops + EventOps>(
    ops: &mut O,
    policy: &LoginPolicy,
    source: IpAddr,
    account: &str,
    now: u64,
) -> io::Result<()> {
    let s = Scopes::of(source, account);
    for (scope, limits, name) in [
        (&s.source_account, &policy.source_account, "source_account"),
        (&s.source, &policy.source, "source"),
        (&s.account, &policy.account, "account"),
    ] {
        if lock_left(ops, scope, now)?.is_some() {
            continue;
        }
        // A stale credential on one phone must not block the office network.
        // Count this target once per source window across all protocol workers.
        if name == "source" && ops.incr(&target_key(&s.source_account), limits.window_secs)? > 1 {
            continue;
        }
        let history = attempts_key(scope);
        let full = ops
            .recent(
                &history,
                now,
                limits.max_failures.max(1),
                limits.window_secs,
            )?
            .is_some_and(|first| now.saturating_sub(first) < limits.window_secs);
        if full {
            let strikes = ops.incr(&strike_key(scope), STRIKE_MEMORY_SECS)?;
            let secs = lock_secs(limits, u32::try_from(strikes - 1).unwrap_or(u32::MAX));
            ops.set(&lock_key(scope), now + secs, secs)?;
            ops.del(&[history])?;
            let account = loggable_account(account);
            tracing::warn!(event = "auth_lockout", scope = name, %source, account, lock_secs = secs);
            // one source against one account is most often the owner
            // mistyping or an old device retrying, so it raises nothing
            let (kind, subject) = match name {
                "source" => (Kind::SourceLocked, source.to_string()),
                "account" => (Kind::AccountLocked, account.clone()),
                _ => continue,
            };
            let detail = format!(
                "{} failed sign-ins within {} minutes (the last from {source}, as {account}); locked for {} minutes",
                limits.max_failures,
                limits.window_secs / 60,
                secs / 60
            );
            alerts::raise(
                ops,
                &Alert {
                    kind,
                    subject,
                    at: now,
                    detail,
                    facts: vec![
                        Fact::Failures {
                            count: u64::from(limits.max_failures),
                            minutes: limits.window_secs / 60,
                        },
                        Fact::LastAttempt {
                            source: source.to_string(),
                            account: account.clone(),
                        },
                        Fact::LockedFor { minutes: secs / 60 },
                    ],
                },
            )?;
        }
    }
    let total = count_failure(ops, GLOBAL, policy.global_window_secs, now)?;
    if total == u64::from(policy.global_max_failures) {
        tracing::warn!(event = "auth_lockout", scope = "global", failures = total);
        let detail = format!(
            "{total} failed sign-ins server-wide within {} minutes; unfamiliar sources with recent failures are refused until the count drops",
            policy.global_window_secs / 60
        );
        let alert = Alert {
            kind: Kind::GlobalLocked,
            subject: "*".into(),
            at: now,
            detail,
            facts: vec![Fact::Failures {
                count: total,
                minutes: policy.global_window_secs / 60,
            }],
        };
        alerts::raise(ops, &alert)?;
    }
    Ok(())
}

/// Record a successful sign-in.
pub fn record_success<O: Ops + EventOps>(
    ops: &mut O,
    policy: &LoginPolicy,
    source: IpAddr,
    account: &str,
    now: u64,
) -> io::Result<()> {
    let s = Scopes::of(source, account);
    ops.del(&[
        strike_key(&s.source_account),
        attempts_key(&s.source_account),
        attempts_key(&s.account),
    ])?;
    record_familiar(ops, policy, source, account, now)
}

pub(crate) fn record_familiar<O: Ops + EventOps>(
    ops: &mut O,
    policy: &LoginPolicy,
    source: IpAddr,
    account: &str,
    now: u64,
) -> io::Result<()> {
    let s = Scopes::of(source, account);
    ops.hset(
        &s.familiar_key,
        &s.familiar_field,
        now,
        policy.familiar_secs,
    )?;
    let mut seen = ops.hgetall(&s.familiar_key)?;
    seen.sort_by_key(|(_, at)| std::cmp::Reverse(*at));
    let stale: Vec<String> = seen
        .into_iter()
        .enumerate()
        .filter(|(rank, (_, at))| {
            *rank >= policy.familiar_max || at.saturating_add(policy.familiar_secs) <= now
        })
        .map(|(_, (field, _))| field)
        .collect();
    if !stale.is_empty() {
        ops.hdel(&s.familiar_key, &stale)?;
    }
    networks::many_networks(ops, &s, account, now)
}
