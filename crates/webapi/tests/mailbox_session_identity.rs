//! An address can be reused by a new account. A saved login belongs to the
//! principal and mailbox that issued it.
mod live;

use mailrs_core_api::method::admin::AccountIdentity;
use reqwest::Method;
use serde_json::{Value, json};
use std::time::Duration;

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn an_old_login_cannot_follow_an_address_to_a_new_owner() {
    let url = "mem://mailrs-mailbox-session-identity";
    // SAFETY: this test binary has one test, before any servers start.
    unsafe { std::env::set_var("MAILRS_KEVY_URL", url) };
    let live = live::start(url).await;
    let address = "reused@example.test";
    live.add_account(address, "pw").await;
    let mut account: Value =
        serde_json::from_str(&live.mailbox.get_account_blob(address).unwrap().unwrap()).unwrap();
    let original: AccountIdentity = serde_json::from_value(account["identity"].clone()).unwrap();
    let token = live.login(address, "pw").await;
    live.confirm(&token, "pw").await;
    let (status, minted) = live
        .call(
            Method::POST,
            "/api/agent/keys",
            &token,
            Some(json!({"name":"observer","scopes":["mail:read"]})),
        )
        .await;
    assert_eq!(status, 200);
    let key = minted["secret"].as_str().unwrap();
    assert_eq!(
        live.call(Method::GET, "/api/auth/me", key, None).await.0,
        200
    );
    let mut agent_stream = live.mcp(key).await.open_stream().await;
    assert_eq!(agent_stream.status(), 200);
    let mut stream = live
        .http
        .get(format!("{}/jmap/eventsource/?ping=5", live.base))
        .bearer_auth(&token)
        .send()
        .await
        .unwrap();
    assert_eq!(stream.status(), 200);

    let (status, device) = live
        .call(
            Method::POST,
            "/api/auth/app-passwords",
            &token,
            Some(json!({"name":"device"})),
        )
        .await;
    assert_eq!(status, 201);
    let mut basic_streams = Vec::new();
    for secret in ["pw", device["password"].as_str().unwrap()] {
        let response = live
            .http
            .get(format!("{}/jmap/eventsource/?ping=5", live.base))
            .header("x-forwarded-proto", "https")
            .basic_auth(address, Some(secret))
            .send()
            .await
            .unwrap();
        assert_eq!(response.status(), 200);
        basic_streams.push(response);
    }

    // Model a restored session store alongside a different directory generation.
    let replacement = AccountIdentity::generate();
    assert_ne!(original, replacement);
    account["identity"] = json!(replacement);
    live.mailbox
        .upsert_account(address, &account.to_string())
        .unwrap();
    assert_eq!(
        live.call(Method::GET, "/api/auth/me", &token, None).await.0,
        401
    );
    assert_eq!(
        live.http
            .get(format!("{}/mcp", live.base))
            .bearer_auth(&token)
            .send()
            .await
            .unwrap()
            .status(),
        401
    );
    assert_eq!(
        live.call(Method::GET, "/api/auth/me", key, None).await.0,
        401
    );
    assert_eq!(
        live.http
            .get(format!("{}/mcp", live.base))
            .bearer_auth(key)
            .send()
            .await
            .unwrap()
            .status(),
        401
    );
    tokio::time::timeout(Duration::from_secs(15), async {
        while stream.chunk().await.unwrap().is_some() {}
        while agent_stream.chunk().await.unwrap().is_some() {}
        for mut basic in basic_streams {
            while basic.chunk().await.unwrap().is_some() {}
        }
    })
    .await
    .expect("the old mailbox subscription closes");
    let old_device = live
        .http
        .get(format!("{}/.well-known/jmap", live.base))
        .header("x-forwarded-proto", "https")
        .basic_auth(address, Some(device["password"].as_str().unwrap()))
        .send()
        .await
        .unwrap();
    assert_eq!(
        old_device.status(),
        401,
        "the old device also cannot establish a new connection"
    );
    let new_token = live.login(address, "pw").await;
    let (_, keys) = live
        .call(Method::GET, "/api/agent/keys", &new_token, None)
        .await;
    assert_eq!(keys["items"], json!([]));
    let path = format!("/api/agent/keys/{}", minted["id"].as_i64().unwrap());
    assert_eq!(
        live.call(Method::DELETE, &path, &new_token, None).await.0,
        204
    );
    account["identity"] = json!(original);
    live.mailbox
        .upsert_account(address, &account.to_string())
        .unwrap();
    assert_eq!(
        live.call(Method::GET, "/api/auth/me", key, None).await.0,
        200,
        "the replacement mailbox cannot revoke the original mailbox's key"
    );
    account["identity"] = json!(replacement);
    live.mailbox
        .upsert_account(address, &account.to_string())
        .unwrap();
    let (status, devices) = live
        .call(Method::GET, "/api/auth/app-passwords", &new_token, None)
        .await;
    assert_eq!(status, 200);
    assert_eq!(
        devices,
        json!([]),
        "the new owner cannot inspect the previous owner's device names"
    );
    assert_eq!(
        live.call(Method::GET, "/api/auth/me", &new_token, None)
            .await
            .0,
        200
    );

    account.as_object_mut().unwrap().remove("identity");
    live.mailbox
        .upsert_account(address, &account.to_string())
        .unwrap();
    assert_eq!(
        live.call(Method::GET, "/api/auth/me", &new_token, None)
            .await
            .0,
        401
    );
    let legacy = live.login(address, "pw").await;
    assert_eq!(
        live.call(Method::GET, "/api/auth/me", &legacy, None)
            .await
            .0,
        200
    );
    account["identity"] = json!(AccountIdentity::generate());
    live.mailbox
        .upsert_account(address, &account.to_string())
        .unwrap();
    assert_eq!(
        live.call(Method::GET, "/api/auth/me", &legacy, None)
            .await
            .0,
        401
    );
}
