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
    let mut authenticator = SoftPasskey::new(true);
    let credential = authenticator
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
    management_session(&live, &mut authenticator, ORIGIN).await;
}

fn cookie(response: &reqwest::Response, name: &str) -> String {
    let prefix = format!("{name}=");
    let value = response
        .headers()
        .get_all("set-cookie")
        .iter()
        .filter_map(|h| h.to_str().ok())
        .find(|value| value.starts_with(&prefix))
        .expect("expected cookie");
    assert!(
        value.contains("HttpOnly") && value.contains("Secure") && value.contains("SameSite=Strict")
    );
    value.split(';').next().unwrap().to_owned()
}

async fn sign_in(
    live: &live::Live,
    authenticator: &mut SoftPasskey,
    origin: &str,
    username: &str,
) -> reqwest::Response {
    let response = live
        .http
        .post(format!("{}/api/management/login/start", live.base))
        .header("origin", origin)
        .json(&json!({"username":username}))
        .send()
        .await
        .unwrap();
    assert_eq!(response.status(), 200);
    let flow = cookie(&response, "__Host-mailrs_admin_flow");
    let assertion = authenticator
        .do_authentication(Url::parse(origin).unwrap(), response.json().await.unwrap())
        .unwrap();
    let finish = || {
        live.http
            .post(format!("{}/api/management/login/finish", live.base))
            .header("origin", origin)
            .header("cookie", &flow)
            .json(&assertion)
            .send()
    };
    let result = finish().await.unwrap();
    assert_eq!(finish().await.unwrap().status(), 401);
    result
}

async fn management_session(live: &live::Live, authenticator: &mut SoftPasskey, origin: &str) {
    assert_eq!(
        sign_in(live, authenticator, origin, "another")
            .await
            .status(),
        401
    );
    let result = sign_in(live, authenticator, origin, "test.owner").await;
    assert_eq!(result.status(), 204);
    let management = cookie(&result, "__Host-mailrs_admin");
    let get = |path: &str, cookies: &str| {
        live.http
            .get(format!("{}{path}", live.base))
            .header("cookie", cookies)
            .send()
    };
    assert_eq!(
        get("/api/auth/me", &management).await.unwrap().status(),
        401
    );
    live.add_account("owner@example.test", "pw").await;
    let token = live.login("owner@example.test", "pw").await;
    let mailbox = format!("mailrs_session={token}");
    assert_eq!(
        get("/api/management/session", &mailbox)
            .await
            .unwrap()
            .status(),
        401
    );
    let both = format!("{mailbox}; {management}");
    let admin: serde_json::Value = get("/api/management/session", &both)
        .await
        .unwrap()
        .json()
        .await
        .unwrap();
    assert_eq!(admin["username"], "test.owner");
    let logout = |from: &str, csrf: &str| {
        live.http
            .post(format!("{}/api/management/logout", live.base))
            .header("cookie", &both)
            .header("origin", from)
            .header("x-mailrs-admin-csrf", csrf)
            .send()
    };
    let csrf = admin["csrf_token"].as_str().unwrap();
    assert_eq!(
        logout("https://elsewhere.example.test", csrf)
            .await
            .unwrap()
            .status(),
        403
    );
    assert_eq!(logout(origin, "wrong").await.unwrap().status(), 403);
    assert_eq!(logout(origin, csrf).await.unwrap().status(), 204);
    assert_eq!(
        get("/api/management/session", &both)
            .await
            .unwrap()
            .status(),
        401
    );
    assert_eq!(get("/api/auth/me", &both).await.unwrap().status(), 200);

    let result = sign_in(live, authenticator, origin, "test.owner").await;
    assert_eq!(result.status(), 204);
    let management = cookie(&result, "__Host-mailrs_admin");
    let (status, _) = live
        .call(reqwest::Method::POST, "/api/auth/logout", &token, None)
        .await;
    assert!((200..300).contains(&status));
    assert_eq!(get("/api/auth/me", &mailbox).await.unwrap().status(), 401);
    assert_eq!(
        get("/api/management/session", &management)
            .await
            .unwrap()
            .status(),
        200
    );
}
