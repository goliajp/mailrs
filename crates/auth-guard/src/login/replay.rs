//! Offline counterfactual for chronological, pseudonymized authentication events.
//! Only aggregates leave the replay. A web challenge is counted as friction;
//! assume the user completes it so one challenge does not inflate later counts.

use super::{
    LoginPolicy, MemoryOps, Ops, Verdict, challenge_key, interactive, looks_like_address,
    record_failure, record_familiar, record_success,
};
use crate::events::{Channel, Credential, LoginEvent, Outcome, PRODUCT};
use std::{
    collections::{HashMap, HashSet},
    io,
    net::IpAddr,
};

/// Replay interactive and mail-protocol password events under the supplied policy.
/// Earlier rows establish policy state. Only successes at or after `measure_from`
/// identify shared exits and contribute to the reported impact.
pub fn summarize(
    events: impl IntoIterator<Item = io::Result<LoginEvent>>,
    policy: &LoginPolicy,
    measure_from: u64,
) -> io::Result<serde_json::Value> {
    let mut ops = MemoryOps::default();
    let mut first = None;
    let mut last = None;
    let mut skipped = 0u64;
    let mut measured_rows = 0u64;
    let mut measured_skipped = 0u64;
    let mut measured_locked = 0u64;
    let mut observed = 0u64;
    let mut exits: HashMap<IpAddr, HashSet<String>> = HashMap::new();
    let mut affected = HashSet::new();
    let mut refused = 0u64;
    let mut challenged = 0u64;
    for event in events {
        let e = event?;
        let now = e.occurred_at;
        if last.is_some_and(|t| now < t) {
            return Err(io::Error::new(
                io::ErrorKind::InvalidData,
                "events must be chronological",
            ));
        }
        first.get_or_insert(now);
        last = Some(now);
        if now >= measure_from {
            measured_rows += 1;
        }
        let web = e.channel == Channel::Web;
        let verify = e.channel == Channel::Verify;
        let reset = web && e.credential == Credential::ResetCode;
        let mail = matches!(
            e.channel,
            Channel::Imap
                | Channel::Pop3
                | Channel::Managesieve
                | Channel::Smtp
                | Channel::Dav
                | Channel::Jmap
        );
        if e.product != PRODUCT
            || !looks_like_address(&e.account)
            || !(web && matches!(e.credential, Credential::Password | Credential::Totp)
                || reset
                || verify
                    && matches!(
                        e.credential,
                        Credential::Password | Credential::Totp | Credential::RecoveryCode
                    )
                || mail && matches!(e.credential, Credential::Password | Credential::AppPassword))
            || !matches!(
                e.result,
                Outcome::BadPassword | Outcome::NoAccount | Outcome::MfaFailed | Outcome::Ok
            )
        {
            skipped += 1;
            if now >= measure_from {
                measured_skipped += 1;
                measured_locked += u64::from(e.result == Outcome::Locked);
            }
            continue;
        }
        let account = e.account.trim().to_lowercase();
        let source = crate::normalize_ip(e.source_ip);
        let (verdict, proof) = interactive(ops.at(now), policy, source, &account, now)?;
        let application = e.credential == Credential::AppPassword;
        let denied = verdict != Verdict::Allowed || (proof > 0 && !web && !application);
        if e.result == Outcome::Ok && !verify && !reset && now >= measure_from {
            observed += 1;
            exits.entry(source).or_default().insert(account.clone());
            if denied || (web && proof > 0) {
                affected.insert((source, account.clone()));
                if denied {
                    refused += 1;
                } else {
                    challenged += 1;
                }
            }
        }
        if denied {
            continue;
        }
        if e.result != Outcome::Ok {
            record_failure(&mut ops, policy, source, &account, now)?;
        } else if application {
            record_familiar(&mut ops, policy, source, &account, now)?;
        } else if !verify || e.credential == Credential::Password {
            if web && !reset && proof > 0 {
                ops.del(&[challenge_key(&account)])?;
            }
            record_success(&mut ops, policy, source, &account, now)?;
        }
    }
    let shared_accounts: HashSet<_> = exits
        .values()
        .filter(|accounts| accounts.len() > 1)
        .flatten()
        .collect();
    let shared_affected: HashSet<_> = affected
        .iter()
        .filter(|(source, _)| exits[source].len() > 1)
        .map(|(_, account)| account)
        .collect();
    Ok(serde_json::json!({
        "first_event": first, "last_event": last, "measure_from": measure_from,
        "warmup_seconds": first.map(|t| measure_from.min(last.unwrap_or(t)).saturating_sub(t)),
        "excluded_rows": skipped, "measurement_rows": measured_rows,
        "measurement_excluded_rows": measured_skipped, "measurement_previously_locked_rows": measured_locked,
        "observed_accounts_on_shared_exits": shared_accounts.len(), "observed_successes": observed,
        "projected_refused_successes": refused, "projected_challenged_successes": challenged,
        "shared_exits": exits.values().filter(|accounts| accounts.len() > 1).count(),
        "affected_accounts_on_shared_exits": shared_affected.len()
    }))
}

#[cfg(test)]
mod tests {
    use super::*;
    fn row(at: u64, source: &str, account: &str, result: Outcome) -> io::Result<LoginEvent> {
        let mut e = LoginEvent::new(
            Channel::Web,
            Credential::Password,
            source.parse().unwrap(),
            account,
            result,
        );
        e.occurred_at = at;
        Ok(e)
    }
    #[test]
    fn shared_exit_counts_distinct_legitimate_accounts_after_warmup() {
        let source = "192.0.2.1";
        let mut rows: Vec<_> = (1..=5)
            .map(|i| {
                row(
                    i,
                    source,
                    &format!("guess{i}@example.test"),
                    Outcome::BadPassword,
                )
            })
            .collect();
        for (at, account) in [
            (10, "a@example.test"),
            (11, "b@example.test"),
            (12, "a@example.test"),
        ] {
            rows.push(row(at, source, account, Outcome::Ok));
        }
        let out = summarize(rows, &LoginPolicy::default(), 10).unwrap();
        assert_eq!(out["shared_exits"], 1);
        assert_eq!(out["projected_refused_successes"], 3);
        assert_eq!(out["affected_accounts_on_shared_exits"], 2);
    }
    #[test]
    fn rejects_reversed_input() {
        let rows = [3, 2].map(|i| row(i, "192.0.2.1", "a@example.test", Outcome::Ok));
        assert!(summarize(rows, &LoginPolicy::default(), 0).is_err());
    }
}
