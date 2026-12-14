//! An account sends at most its 24 hours' worth: the message over the
//! limit is refused with 429 and a `Retry-After`, nothing of it is queued,
//! and the refusal shows in `/api/health` for the ops daemon. A message
//! with more than 100 recipients is refused whatever the account has left.
//!
//! Against a real kevy-server: the queue write is pipelined.

mod live;

use mailrs_core_sidestate::families::outbound::{self as ob, send_limit};
use reqwest::Method;
use serde_json::json;

const ALICE: &str = "alice@example.test";

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn the_message_over_the_limit_is_refused_with_a_time_to_retry() {
    let (_kevy, kevy) = mailrs_test_docker::kevy::kevy_server().await;
    let tmp = tempfile::tempdir().expect("tmp");
    // SAFETY: the only test in this binary, before anything reads them
    unsafe {
        std::env::set_var("MAILRS_KEVY_URL", &kevy);
        std::env::set_var("MAILRS_MAILDIR", tmp.path());
    }
    let live = live::start(&kevy).await;
    live.add_account(ALICE, "pw").await;
    let alice = live.login(ALICE, "pw").await;
    let mut c = kevy_client::Connection::connect(&kevy).unwrap();
    send_limit::set_override(
        &mut c,
        ALICE,
        send_limit::Limits {
            messages: 2,
            recipients: 3,
        },
    )
    .unwrap();
    let mail = |to: Vec<String>| json!({ "from": ALICE, "to": to, "subject": "hi", "body": "x" });
    let one = vec!["bob@example.test".to_string()];
    let jobs = |c: &mut kevy_client::Connection| c.keys(ob::JOB_PATTERN).unwrap().len();

    // 101 recipients is over every account's per-message ceiling
    let many: Vec<String> = (0..101).map(|i| format!("r{i}@example.test")).collect();
    let (status, got) = live
        .call(Method::POST, "/api/mail/send", &alice, Some(mail(many)))
        .await;
    assert_eq!(
        (status, got["error"].as_str()),
        (400, Some("too_many_recipients"))
    );

    // two recipients, then one: the recipient ceiling of three is reached
    let two = vec!["a@example.test".to_string(), "b@example.test".to_string()];
    let (status, got) = live
        .call(Method::POST, "/api/mail/send", &alice, Some(mail(two)))
        .await;
    assert_eq!(status, 200, "{got}");
    let (status, got) = live
        .call(
            Method::POST,
            "/api/mail/send",
            &alice,
            Some(mail(one.clone())),
        )
        .await;
    assert_eq!(status, 200, "{got}");
    let queued = jobs(&mut c);
    assert_eq!(queued, 3);

    // the third message is over the message ceiling of two
    let res = live
        .http
        .post(format!("{}/api/mail/send", live.base))
        .bearer_auth(&alice)
        .json(&mail(one))
        .send()
        .await
        .unwrap();
    assert_eq!(res.status(), 429);
    let retry: i64 = res
        .headers()
        .get("retry-after")
        .and_then(|v| v.to_str().ok())
        .and_then(|v| v.parse().ok())
        .expect("a Retry-After in seconds");
    assert!(
        (send_limit::WINDOW_SECS - 120..=send_limit::WINDOW_SECS).contains(&retry),
        "{retry}"
    );
    let got: serde_json::Value = res.json().await.unwrap();
    assert_eq!(got["error"], "send_limit_reached");
    assert_eq!(got["exceeded"], "messages");
    assert_eq!(got["retry_after"], retry);
    assert_eq!(jobs(&mut c), queued, "a refused message was queued");

    let (status, health) = live.call(Method::GET, "/api/health", "", None).await;
    assert_eq!(status, 200);
    assert_eq!(
        health["send_limit"]["refused_24h"], 1,
        "{}",
        health["send_limit"]
    );
    assert_eq!(health["send_limit"]["accounts"], json!([ALICE]));
}
