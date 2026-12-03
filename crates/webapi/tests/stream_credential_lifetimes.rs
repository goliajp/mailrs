//! Passive streams observe credentials without extending their lifetimes.
mod live;

use mailrs_auth_guard::app_passwords::{Policy, set_policy};
use mailrs_core_sidestate::keys::session::session_key;
use reqwest::{Method, Response};
use serde_json::json;
use std::time::Duration;

async fn until_closed(mut response: Response) {
    while response.chunk().await.expect("stream read").is_some() {}
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn expiry_and_password_policy_apply_to_established_streams() {
    let (_store, url) = mailrs_test_docker::kevy::kevy_server().await;
    // SAFETY: the only test in this binary, before the application starts.
    unsafe { std::env::set_var("MAILRS_KEVY_URL", &url) };
    let live = live::start(&url).await;
    let user = "streams@example.test";
    live.add_account(user, "pw").await;
    let owner = live.login(user, "pw").await;
    live.confirm(&owner, "pw").await;
    let mut db = kevy_client::Connection::connect(&url).unwrap();

    // Renewing authenticates the existing record without rewriting its contents.
    let key = session_key(&owner);
    let mut row: serde_json::Value =
        serde_json::from_slice(&db.get(key.as_bytes()).unwrap().unwrap()).unwrap();
    row["last_seen_unix"] = json!(1);
    row["created_at_unix"] = json!(1);
    let old = serde_json::to_vec(&row).unwrap();
    db.set_with_ttl(key.as_bytes(), &old, Duration::from_secs(60))
        .unwrap();
    let (status, sessions) = live
        .call(Method::GET, "/api/auth/sessions", &owner, None)
        .await;
    assert_eq!(status, 200);
    assert!(sessions[0]["last_seen"].as_i64().unwrap() >= chrono::Utc::now().timestamp() - 5);
    assert_eq!(db.get(key.as_bytes()).unwrap(), Some(old));

    let end = chrono::Utc::now() + chrono::Duration::seconds(30);
    let (status, created) = live
        .call(
            Method::POST,
            "/api/agent/keys",
            &owner,
            Some(json!({"name":"short-lived","scopes":["mail:read"],"expires_at":end})),
        )
        .await;
    assert_eq!(status, 200);
    let secret = created["secret"].as_str().unwrap();
    let mcp = live.mcp(secret).await.open_stream().await;
    let jmap = format!("{}/jmap/eventsource/?ping=5", live.base);
    let mailbox = live
        .http
        .get(&jmap)
        .bearer_auth(&owner)
        .send()
        .await
        .unwrap();
    let password = live
        .http
        .get(&jmap)
        .header("x-forwarded-proto", "https")
        .basic_auth(user, Some("pw"))
        .send()
        .await
        .unwrap();
    for (name, response) in [
        ("MCP", &mcp),
        ("mailbox JMAP", &mailbox),
        ("Basic JMAP", &password),
    ] {
        assert_eq!(response.status(), 200, "{name} stream");
    }
    assert!(chrono::Utc::now() < end);
    set_policy(&mut db, user, Policy::AppOnly).unwrap();
    // Leave at least one observation interval before natural session expiry.
    db.expire(key.as_bytes(), Duration::from_secs(8)).unwrap();
    tokio::time::timeout(Duration::from_secs(20), async {
        tokio::join!(until_closed(mailbox), until_closed(password));
    })
    .await
    .expect("idle JMAP streams release their slots");
    assert_eq!(db.exists(&[key.as_bytes()]).unwrap(), 0);
    tokio::time::timeout(Duration::from_secs(40), until_closed(mcp))
        .await
        .expect("MCP closes after key expiry");
    assert!(
        chrono::Utc::now() >= end,
        "active key lost its stream before expiry"
    );
    let (status, _) = live.call(Method::GET, "/api/auth/me", secret, None).await;
    assert_eq!(status, 401);
    let status = live
        .http
        .get(format!("{}/mcp", live.base))
        .bearer_auth(secret)
        .send()
        .await
        .unwrap()
        .status();
    assert_eq!(status, 401);
}
