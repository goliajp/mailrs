//! A stopped policy store must refuse even a valid password without telling
//! the user their IP is banned or issuing a mailbox session.
mod live;

#[tokio::test]
async fn a_guard_outage_returns_service_unavailable_without_a_cookie() {
    // SAFETY: one test in this executable, before building the router.
    unsafe { std::env::set_var("MAILRS_KEVY_URL", "kevy://127.0.0.1:1") };
    let live = live::start("mem://available-mailbox-for-guard-outage").await;
    let address = "operator@example.test";
    live.add_account(address, "valid-password").await;
    let response = live
        .http
        .post(format!("{}/api/auth/login", live.base))
        .json(&serde_json::json!({"address":address,"password":"valid-password"}))
        .send()
        .await
        .unwrap();
    assert_eq!(response.status(), 503);
    assert!(!response.headers().contains_key("set-cookie"));
}
