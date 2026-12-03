use crate::live::Live;
use serde_json::Value;

pub(super) async fn check(
    live: &Live,
    origin: &str,
    owner: &str,
    proof: &str,
    delegate: &str,
    delegated_proof: &str,
    actor: &Value,
) {
    for (path, audit, expected) in [
        ("/api/admin/reconcile-maildir", "maildir.count", 200),
        (
            "/api/admin/cache/flush-conversations",
            "cache.flush_conversations",
            204,
        ),
    ] {
        let request = |cookie: &str, csrf: &str| {
            live.http
                .post(format!("{}{path}", live.base))
                .header("cookie", cookie)
                .header("origin", origin)
                .header("x-mailrs-admin-csrf", csrf)
                .send()
        };
        assert_eq!(
            request(delegate, delegated_proof).await.unwrap().status(),
            403
        );
        assert_eq!(request(owner, "").await.unwrap().status(), 403);
        let response = request(owner, proof).await.unwrap();
        assert_eq!(response.status(), expected);
        if expected == 200 {
            let result: Value = response.json().await.unwrap();
            assert!(result["users_scanned"].as_u64().unwrap() >= 1);
            assert!(result["messages_seen"].as_u64().unwrap() >= 1);
        }
        assert!(
            live.audit_facts(audit)
                .iter()
                .any(|row| row["actor"] == *actor)
        );
    }
}
