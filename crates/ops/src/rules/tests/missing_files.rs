//! `message_files_unreadable`: one alert per recorded message, notified
//! when it first appears and not again, and the check itself watched for
//! stopping.

use std::sync::Arc;

use mailrs_core_api::method::ops::{MissingFileWire, MissingFilesWire};

use super::*;
use crate::engine::Engine;
use crate::engine::machine::{NoticeKind, Phase};
use crate::store::Store;

const RULE: &str = "message_files_unreadable";

fn record(message: &str) -> MissingFileWire {
    MissingFileWire {
        user: "u@x".into(),
        thread: "t1".into(),
        message: message.into(),
        blob_ref: Some("1700000000.M1P1.host".into()),
        reason: "maildir file not read".into(),
        first_seen: NOW - 86_400,
    }
}

fn with(now: i64, records: &[&str], total: u64) -> Snapshot {
    let mut s = healthy(now);
    if let Reading::Got(o) = &mut s.fastcore_ops {
        o.missing_files = Some(MissingFilesWire {
            checked_at: now - 3600,
            total,
            records: records.iter().map(|m| record(m)).collect(),
        });
    }
    s
}

#[test]
fn each_recorded_message_holds_and_the_check_is_clear() {
    let s = with(NOW, &["m1", "m2"], 2);
    holds(RULE, &s, "u@x m1");
    holds(RULE, &s, "u@x m2");
    clear(RULE, &s, "maildir");
    clear(RULE, &healthy(NOW), "maildir");
}

#[test]
fn more_recorded_than_listed_holds_on_the_check() {
    holds(RULE, &with(NOW, &["m1"], 3), "maildir");
}

#[test]
fn a_check_that_stopped_holds() {
    let mut s = with(NOW, &[], 0);
    if let Reading::Got(o) = &mut s.fastcore_ops {
        o.missing_files.as_mut().unwrap().checked_at = NOW - 16 * 86_400;
    }
    holds(RULE, &s, "maildir");
}

#[test]
fn no_check_yet_holds_only_on_fastcore_a_day_after_start() {
    let mut s = healthy(NOW);
    if let Reading::Got(o) = &mut s.fastcore_ops {
        o.missing_files = None;
        o.build.started_at = NOW - 3600;
    }
    clear(RULE, &s, "maildir");
    if let Reading::Got(o) = &mut s.fastcore_ops {
        o.build.started_at = NOW - 2 * 86_400;
    }
    holds(RULE, &s, "maildir");
    // pg-core never runs the check
    fastcore(&mut s, |h| {
        h.backend = mailrs_core_api::types::BackendKind::Pg
    });
    clear(RULE, &s, "maildir");
}

#[test]
fn an_unreadable_ops_status_is_no_reading() {
    let mut s = healthy(NOW);
    s.fastcore_ops = Reading::Unreadable("no answer within 5s".into());
    assert!(matches!(
        eval_of(RULE, &s, "maildir"),
        Eval::Unreadable { .. }
    ));
}

/// Notices of this rule over cycles one minute apart.
fn notices(
    e: &mut Engine,
    at: &mut i64,
    cycles: usize,
    f: impl Fn(i64) -> Snapshot,
) -> Vec<(String, NoticeKind)> {
    let mut out = Vec::new();
    for _ in 0..cycles {
        for n in e.evaluate(&f(*at)) {
            if n.rule.name == RULE && n.under.is_none() {
                out.push((n.object.clone(), n.kind));
            }
        }
        *at += 60;
    }
    out
}

#[test]
fn a_new_message_is_notified_once_and_resolved_when_its_record_goes() {
    let store = Arc::new(Store::in_memory().unwrap());
    let mut e = Engine::load(store, 600, NOW).unwrap();
    let mut at = NOW;
    assert!(notices(&mut e, &mut at, 3, healthy).is_empty());
    let one = |now| with(now, &["m1"], 1);
    assert_eq!(
        notices(&mut e, &mut at, 60, one),
        [("u@x m1".to_string(), NoticeKind::Firing)]
    );
    // a second one: only it is notified
    let two = |now| with(now, &["m1", "m2"], 2);
    assert_eq!(
        notices(&mut e, &mut at, 60, two),
        [("u@x m2".to_string(), NoticeKind::Firing)]
    );
    // fastcore cannot be read for twenty minutes: nothing about m1, m2
    let down = |now| {
        let mut s = two(now);
        s.fastcore_ops = Reading::Unreadable("no answer within 5s".into());
        s
    };
    let gap = notices(&mut e, &mut at, 20, down);
    assert!(gap.iter().all(|(o, _)| o == "maildir"), "{gap:?}");
    for m in ["u@x m1", "u@x m2"] {
        assert_eq!(e.state(RULE, m).unwrap().phase, Phase::Unknown, "{m}");
    }
    assert!(
        notices(&mut e, &mut at, 60, two)
            .iter()
            .all(|(o, _)| o == "maildir")
    );
    assert_eq!(e.state(RULE, "u@x m1").unwrap().phase, Phase::Firing);
    // m1's record is dropped (its file reads again, or it was deleted):
    // resolved on the first reading without it
    let after = notices(&mut e, &mut at, 1, |now| with(now, &["m2"], 1));
    assert_eq!(after, [("u@x m1".to_string(), NoticeKind::Resolved)]);
    assert!(notices(&mut e, &mut at, 60, |now| with(now, &["m2"], 1)).is_empty());
}
