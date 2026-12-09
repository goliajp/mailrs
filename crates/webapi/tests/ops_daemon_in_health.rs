//! The health answer says when the ops daemon last read the core, so a
//! watch outside the host can tell the daemon stopped: null before any
//! read, still null after a read the core refused, and set by one made with
//! the daemon's token.

mod live;

use sha2::Digest;

const KEVY: &str = "mem://webapi-ops-daemon-in-health";
const TOKEN: &str = "ops-daemon-token-for-the-test";

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn health_tells_when_the_ops_daemon_last_read_the_core() {
    // SAFETY: the only test in this binary, before either service starts
    unsafe {
        std::env::set_var("MAILRS_KEVY_URL", KEVY);
        std::env::set_var(
            "MAILRS_OPS_TOKEN_SHA256",
            hex::encode(sha2::Sha256::digest(TOKEN.as_bytes())),
        );
    }
    let live = live::start(KEVY).await;
    let health = || async {
        let v: serde_json::Value = live
            .http
            .get(format!("{}/api/health", live.base))
            .send()
            .await
            .unwrap()
            .json()
            .await
            .unwrap();
        v["ops_daemon"].clone()
    };
    let poll = |bearer: &'static str| {
        live.http
            .get(format!(
                "{}{}",
                live.core_url,
                mailrs_core_api::method::ops::PATH_OPS_STATUS
            ))
            .bearer_auth(bearer)
            .send()
    };

    let never = health().await;
    assert!(never["last_seen_at"].is_null(), "{never}");
    assert!(never["age_secs"].is_null(), "{never}");

    assert_eq!(poll("not-the-token").await.unwrap().status(), 401);
    let refused = health().await;
    assert!(refused["last_seen_at"].is_null(), "{refused}");
    assert!(refused["age_secs"].is_null(), "{refused}");

    let before = chrono::Utc::now().timestamp();
    assert_eq!(poll(TOKEN).await.unwrap().status(), 200);
    let seen = health().await;
    let at = seen["last_seen_at"].as_i64().expect("set by the read");
    assert!(at >= before, "{seen}");
    let age = seen["age_secs"].as_i64().expect("age with a time");
    assert!((0..60).contains(&age), "{seen}");
}
