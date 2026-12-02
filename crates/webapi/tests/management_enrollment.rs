//! First-factor registration against the real HTTP router and network store.
mod live;

use base64::{Engine, engine::general_purpose::URL_SAFE_NO_PAD};
use mailrs_core_sidestate::installation::{enrollment::issue, initialize};
use serde_json::json;
use webauthn_authenticator_rs::{prelude::*, softpasskey::SoftPasskey};

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn register_and_persist_a_founders_passkey_without_a_mailbox() {
    const ORIGIN: &str = "https://admin.example.test";
    let (_server, url) = mailrs_test_docker::kevy::kevy_server().await;
    // This integration binary contains only this test.
    unsafe {
        std::env::set_var("MAILRS_ADMIN_ORIGIN", ORIGIN);
        std::env::set_var("MAILRS_KEVY_URL", &url);
    }
    let live = live::start(&url).await;
    let mut db = kevy_client::Connection::connect(&url).unwrap();
    let admin = initialize(&mut db, "Test.Owner").unwrap();
    let grant = URL_SAFE_NO_PAD.encode([7; 32]);
    issue(&mut db, "test.owner", &grant).unwrap();
    let start = |origin: &str| {
        live.http
            .post(format!("{}/api/management/enrollment/start", live.base))
            .header("origin", origin)
            .json(&json!({"username":"Test.Owner", "grant":grant}))
            .send()
    };
    assert_eq!(
        start("https://mail.example.test").await.unwrap().status(),
        403
    );
    let response = start(ORIGIN).await.unwrap();
    assert_eq!(response.status(), 200);
    let challenge: CreationChallengeResponse = response.json().await.unwrap();
    assert_eq!(
        challenge.public_key.user.id.as_slice(),
        URL_SAFE_NO_PAD.decode(admin.founding_admin_id).unwrap()
    );
    assert_eq!(start(ORIGIN).await.unwrap().status(), 403);
    let credential = SoftPasskey::new(true)
        .do_registration(Url::parse(ORIGIN).unwrap(), challenge)
        .unwrap();
    let finish = |origin: &str| {
        live.http
            .post(format!("{}/api/management/enrollment/finish", live.base))
            .header("origin", origin)
            .json(&json!({"username":"Test.Owner","credential":credential}))
            .send()
    };
    assert_eq!(
        finish("https://mail.example.test").await.unwrap().status(),
        403
    );
    let finished = finish(ORIGIN).await.unwrap();
    assert_eq!(finished.status(), 204);
    assert!(finished.headers().get("set-cookie").is_none());
    assert_eq!(finish(ORIGIN).await.unwrap().status(), 403);
    assert!(issue(&mut db, "test.owner", &grant).is_err());
}
