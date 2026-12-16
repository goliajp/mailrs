//! Subject lines, the summary at the end of maintenance, and the digest:
//! what a reader sees first.

use super::*;

fn message(kind: MessageKind, notices: &[Notice]) -> Message {
    Message {
        id: "1".into(),
        at: T,
        host: "mx.example.test".into(),
        kind,
        notices: notices.iter().map(Sent::from).collect(),
        link: None,
    }
}

/// A mail list cuts the subject short, so the rule and what happened come
/// first; a value that could not be read never reads as the value being bad.
#[test]
fn the_subject_leads_with_the_rule_and_what_happened() {
    let one = message(
        MessageKind::Alerts,
        &[notice("parse_failures", "receiver", "25", T)],
    );
    let full = "[mailrs] parse_failures: receiver - Parse failures are rising";
    assert_eq!(one.subject(false), full);
    assert_eq!(one.mail_text().0, full);
    assert_eq!(one.push_text(false).0, full);
    let minimal = "[mailrs] parse_failures: process - Parse failures are rising";
    assert_eq!(one.push_text(true).0, minimal);
    assert_eq!(one.summary(), minimal);

    let several = message(
        MessageKind::Alerts,
        &[
            notice("spool_stalled", "spool", "1", T),
            notice("crash_loop", "receiver/a", "3", T),
            notice("parse_failures", "core", "25", T),
            notice("parse_failures", "receiver", "25", T),
            notice("outbound_stuck", "sender", "9", T),
        ],
    );
    assert_eq!(
        several.subject(false),
        "[mailrs] 5 alerts (3 critical): spool_stalled, crash_loop, parse_failures, ..."
    );
    assert_eq!(
        message(MessageKind::Test, &[]).subject(false),
        "[mailrs] test: channel check"
    );

    let mut unread = notice("parse_failures", "receiver", "no reading", T);
    unread.kind = NoticeKind::Unreadable;
    let mut back = unread.clone();
    back.kind = NoticeKind::Readable;
    let subject = |n: &Notice| message(MessageKind::Alerts, std::slice::from_ref(n)).subject(false);
    assert_eq!(
        subject(&unread),
        "[mailrs] parse_failures: receiver - Cannot read a value"
    );
    assert_eq!(
        subject(&back),
        "[mailrs] parse_failures: receiver - value readable again"
    );
    let body = message(MessageKind::Alerts, &[unread]).mail_text().1;
    assert!(!body.contains("rising"), "{body}");
}

#[tokio::test]
async fn a_maintenance_window_with_nothing_held_sends_nothing() {
    let (url, inbox) = receiver(0).await;
    let mut c = cfg();
    c.webhook_url = Some(url);
    let mut d = dispatcher(&c);
    d.maintenance_ended(T, T + 100).await;
    assert!(inbox.lock().unwrap().bodies.is_empty());
}

/// The summary at the end of maintenance names the rules it held back, in
/// the subject and in the push title.
#[tokio::test]
async fn the_end_of_maintenance_leads_with_the_rules_held() {
    let (hook, hook_inbox) = receiver(0).await;
    let (push, push_inbox) = receiver(0).await;
    let mut c = cfg();
    c.webhook_url = Some(hook);
    c.push_url = Some(push);
    let mut d = dispatcher(&c);
    d.accept(
        &[
            notice("daemon_unwatched", "ops", "unset", T),
            notice("parse_failures", "receiver", "25", T),
            notice("parse_failures", "core", "30", T),
        ],
        &[],
        true,
        T,
    );
    d.maintenance_ended(T, T + 100).await;
    let want = "[mailrs] held after maintenance: daemon_unwatched, parse_failures";
    let got = hook_inbox.lock().unwrap();
    let v: serde_json::Value = serde_json::from_str(&got.bodies[0].1).unwrap();
    assert_eq!(v["summary"], want, "{v}");
    let pushed = push_inbox.lock().unwrap();
    assert_eq!(pushed.bodies[0].0["title"].to_str().unwrap(), want);
}

/// What went over the hourly budget is named in the digest, rules and
/// objects, at most 20 of them listed.
#[tokio::test]
async fn the_digest_names_what_it_held_back() {
    let (url, inbox) = receiver(0).await;
    let mut c = cfg();
    c.webhook_url = Some(url);
    c.max_per_hour = 1;
    let mut d = dispatcher(&c);
    d.accept(
        &[notice("spool_quarantined", "spool", "1", T)],
        &[],
        false,
        T,
    );
    d.tick(T + 30).await;
    d.accept(
        &[
            notice("parse_failures", "receiver", "25", T + 60),
            notice("crash_loop", "receiver/a", "3", T + 60),
        ],
        &[],
        false,
        T + 60,
    );
    d.tick(T + 90).await;
    let many: Vec<Notice> = (0..25)
        .map(|i| notice("accounts_without_quota", &format!("user{i}"), "1", T + 120))
        .collect();
    d.accept(&many, &[], false, T + 120);
    d.tick(T + 150).await;
    d.tick(T + 3600).await;
    let got = inbox.lock().unwrap();
    assert_eq!(got.bodies.len(), 2, "one alert, then the digest");
    let digest: serde_json::Value = serde_json::from_str(&got.bodies[1].1).unwrap();
    assert_eq!(digest["kind"], "digest");
    assert_eq!(
        digest["summary"],
        "[mailrs] digest: 27 not sent this hour: parse_failures, crash_loop, accounts_without_quota"
    );
    let listed = digest["held_back"].as_array().expect("listed");
    assert_eq!(listed.len(), 20, "{digest}");
    assert_eq!(listed[0]["rule"], "parse_failures");
    assert_eq!(listed[0]["object"], "receiver");
    assert_eq!(listed[1]["object"], "receiver/a");
    assert_eq!(digest["held_back_unlisted"], 7);
}
