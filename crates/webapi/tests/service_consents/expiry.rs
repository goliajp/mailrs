use super::live::Live;
use reqwest::Method;
use serde_json::json;

/// Exercise the deadlines and a real compromise reset independently of restore.
/// The second mailbox still has access after the first mailbox's reset.
pub(super) async fn check(live: &Live, service: &str, operator: &crate::operator::Operator) {
    let path = "/api/auth/service-grants";
    let target = "automation@example.test";
    let peer = "manager@example.test";
    for address in [target, peer] {
        live.add_account(address, "pw").await;
    }
    live.grant(peer, "admin.accounts").await;
    let manager = live.login(peer, "pw").await;
    live.confirm(&manager, "pw").await;
    let mailbox = live.login(target, "pw").await;
    live.confirm(&mailbox, "pw").await;
    let grant = |session: String, ttl: i64| async move {
        let item = format!("{path}/{}", uuid::Uuid::new_v4());
        let body = json!({"service_id":service,"actions":["list_conversations"],"expires_at":chrono::Utc::now().timestamp()+ttl});
        assert_eq!(
            live.call(Method::PUT, &item, &session, Some(body)).await.0,
            201
        );
        let (status, response) = live
            .call(
                Method::POST,
                &format!("{item}/credential"),
                &session,
                Some(json!({})),
            )
            .await;
        assert_eq!(status, 200);
        (item, response["secret"].as_str().unwrap().to_owned())
    };
    let (_, lasting) = grant(mailbox.clone(), 600).await;
    let (_, peer_secret) = grant(manager.clone(), 600).await;
    let check = |token: String| async move {
        live.call(Method::GET, "/api/conversations", &token, None)
            .await
            .0
    };
    let (item, short) = grant(mailbox.clone(), 3).await;
    assert_eq!(check(short.clone()).await, 200);
    tokio::time::sleep(std::time::Duration::from_secs(3)).await;
    assert_eq!(check(short).await, 401);
    let (_, list) = live.call(Method::GET, path, &mailbox, None).await;
    let expired = list["items"]
        .as_array()
        .unwrap()
        .iter()
        .find(|r| item.ends_with(r["id"].as_str().unwrap()))
        .unwrap();
    assert_eq!(expired["status"], "expired");
    assert_eq!(check(lasting.clone()).await, 200);
    let response = operator
        .call(
            live,
            Method::POST,
            "/api/admin/accounts/automation%40example.test/password",
            Some(json!({
                "password":"a much longer recovered password","compromised":{"revoke_key_ids":[]}
            })),
        )
        .await;
    assert_eq!(response.0, 200, "{}", response.1);
    assert_eq!(check(lasting).await, 401);
    assert_eq!(check(peer_secret.clone()).await, 200);
    let path = "/api/admin/accounts/manager%40example.test";
    assert_eq!(operator.call(live, Method::DELETE, path, None).await.0, 204);
    assert_eq!(check(peer_secret.clone()).await, 401);
    assert_eq!(
        operator
            .call(live, Method::POST, &format!("{path}/restore"), None)
            .await
            .0,
        200
    );
    assert_eq!(check(peer_secret).await, 401);
    live.login(peer, "pw").await;
}
