//! A failed status read must not tell the account owner that two-step verification is off.
mod live;

use mailrs_core_sidestate::keys::credentials::totp_key;
use reqwest::Method;

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn reports_only_known_enrollment_states() {
    const STORE: &str = "mem://totp-status";
    const ACCOUNT: &str = "reader@example.test";
    // SAFETY: this is the only test in this binary, before the server starts.
    unsafe { std::env::set_var("MAILRS_KEVY_URL", STORE) };
    let app = live::start(STORE).await;
    app.add_account(ACCOUNT, "test-password").await;
    let session = app.login(ACCOUNT, "test-password").await;
    let mut store = kevy_client::Connection::connect(STORE).unwrap();
    let key = totp_key(ACCOUNT);
    for (value, expected) in [
        (None, Some(false)),
        (Some("1"), Some(true)),
        (Some("invalid"), None),
        (Some("0"), Some(false)),
    ] {
        if let Some(value) = value {
            store
                .hset(key.as_bytes(), &[(b"enabled", value.as_bytes())])
                .unwrap();
        }
        let (status, body) = app
            .call(Method::GET, "/api/auth/totp/status", &session, None)
            .await;
        assert_eq!(status, if expected.is_some() { 200 } else { 500 });
        assert_eq!(body["enabled"].as_bool(), expected);
    }
    store.set(key.as_bytes(), b"wrong type").unwrap();
    let (status, body) = app
        .call(Method::GET, "/api/auth/totp/status", &session, None)
        .await;
    assert_eq!(status, 500);
    assert!(body.get("enabled").is_none());
}
