use crate::live::Live;
use reqwest::Method;
use serde_json::{Value, json};

pub(super) async fn check(
    live: &Live,
    origin: &str,
    operator: &str,
    csrf: &str,
    delegate: &str,
    delegate_csrf: &str,
) {
    let address = "hooks@example.test";
    live.add_account(address, "pw").await;
    let personal = live.login(address, "pw").await;
    let base = "/api/admin/webhook-subscriptions";
    let list = format!("/api/admin/accounts/{address}/webhook-subscriptions");
    let body = json!({"account_address":address,"url":"https://receiver.test/hidden-path?token=hidden-query","event_type":"mail.received","filter_sender":"sender@example.test"});
    let call = |method, path: &str, cookie: &str, proof: &str, body: Option<Value>| {
        let req = live
            .http
            .request(method, format!("{}{path}", live.base))
            .header("cookie", cookie)
            .header("origin", origin)
            .header("x-mailrs-admin-csrf", proof);
        if let Some(body) = body {
            req.json(&body)
        } else {
            req
        }
        .send()
    };
    assert_eq!(
        live.call(Method::POST, base, &personal, Some(body.clone()))
            .await
            .0,
        401
    );
    assert_eq!(
        call(Method::GET, &list, delegate, delegate_csrf, None)
            .await
            .unwrap()
            .status(),
        403
    );
    assert_eq!(
        call(
            Method::POST,
            base,
            delegate,
            delegate_csrf,
            Some(body.clone())
        )
        .await
        .unwrap()
        .status(),
        403
    );
    assert_eq!(
        call(Method::POST, base, operator, "", Some(body.clone()))
            .await
            .unwrap()
            .status(),
        403
    );
    let created = call(Method::POST, base, operator, csrf, Some(body))
        .await
        .unwrap();
    assert_eq!(created.status(), 200);
    let created: Value = created.json().await.unwrap();
    let id = created["id"].as_i64().unwrap();
    assert!(!created["signing_secret"].as_str().unwrap().is_empty());
    let response = call(Method::GET, &list, operator, "", None).await.unwrap();
    assert_eq!(response.status(), 200);
    let response: Value = response.json().await.unwrap();
    let row = &response["items"][0];
    assert_eq!(row["url"], "https://receiver.test");
    assert_eq!(row["filter_sender"], "sender@example.test");
    assert!(row.get("signing_secret").is_none());
    let (status, own) = live
        .call(Method::GET, "/api/agent/webhooks", &personal, None)
        .await;
    assert_eq!(status, 200);
    assert!(own["items"][0].get("signing_secret").is_none());
    assert!(
        own["items"][0]["url"]
            .as_str()
            .unwrap()
            .contains("hidden-query")
    );
    let item = format!("{base}/{id}");
    assert_eq!(
        call(Method::DELETE, &item, delegate, delegate_csrf, None)
            .await
            .unwrap()
            .status(),
        403
    );
    use mailrs_core_sidestate::keys::admin::AUDIT_LOG_COUNTER;
    let mut db =
        kevy_client::Connection::connect(&std::env::var("MAILRS_KEVY_URL").unwrap()).unwrap();
    let counter = db.get(AUDIT_LOG_COUNTER).unwrap().unwrap();
    db.set(AUDIT_LOG_COUNTER, b"invalid counter").unwrap();
    let denied = call(Method::DELETE, &item, operator, csrf, None)
        .await
        .unwrap();
    db.set(AUDIT_LOG_COUNTER, &counter).unwrap();
    assert_eq!(denied.status(), 503);
    assert_eq!(
        call(Method::DELETE, &item, operator, csrf, None)
            .await
            .unwrap()
            .status(),
        204
    );
    assert_eq!(
        call(Method::DELETE, &item, operator, csrf, None)
            .await
            .unwrap()
            .status(),
        404
    );
    db.hset(
        b"admin:webhooks:hooks@example.test",
        &[(b"999".as_slice(), b"broken".as_slice())],
    )
    .unwrap();
    assert_eq!(
        call(Method::GET, &list, operator, "", None)
            .await
            .unwrap()
            .status(),
        500
    );
    db.hdel(b"admin:webhooks:hooks@example.test", &[b"999"])
        .unwrap();
}
