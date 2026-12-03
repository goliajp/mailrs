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
    let sharing = |cookie: &str, csrf: &str| {
        live.http
            .put(format!(
                "{}/api/admin/email-groups/999999/shared",
                live.base
            ))
            .header("cookie", cookie)
            .header("origin", origin)
            .header("x-mailrs-admin-csrf", csrf)
            .json(&serde_json::json!({"shared":true}))
            .send()
    };
    assert_eq!(
        sharing(delegate, delegated_proof).await.unwrap().status(),
        403
    );
    assert_eq!(sharing(owner, "").await.unwrap().status(), 403);
    assert_eq!(sharing(owner, proof).await.unwrap().status(), 404);
    use mailrs_core_sidestate::families::masked_email::submit_log;
    use mailrs_core_sidestate::keys::admin::AUDIT_LOG_COUNTER;
    let mut db =
        kevy_client::Connection::connect(&std::env::var("MAILRS_KEVY_URL").unwrap()).unwrap();
    let row = submit_log::Submission {
        at: 1_700_000_000,
        account: "reader@east.test".into(),
        mask: "amber.ot".into(),
        ip: "203.0.113.9".into(),
    };
    submit_log::append(&mut db, &row).unwrap();
    let read = || {
        live.http
            .get(format!(
                "{}/api/admin/masked-submissions?limit=1",
                live.base
            ))
            .header("cookie", owner)
            .send()
    };
    let counter = db.get(AUDIT_LOG_COUNTER).unwrap().unwrap();
    db.set(AUDIT_LOG_COUNTER, b"invalid counter").unwrap();
    for (method, path) in [
        (reqwest::Method::POST, "/api/admin/groups"),
        (reqwest::Method::DELETE, "/api/admin/groups/999999"),
        (reqwest::Method::PUT, "/api/admin/groups/999999/permissions"),
        (
            reqwest::Method::POST,
            "/api/admin/groups/999999/permissions",
        ),
        (reqwest::Method::POST, "/api/admin/groups/999999/members"),
        (
            reqwest::Method::DELETE,
            "/api/admin/groups/999999/members/test",
        ),
        (reqwest::Method::POST, "/api/admin/email-groups"),
        (reqwest::Method::DELETE, "/api/admin/email-groups/999999"),
        (
            reqwest::Method::POST,
            "/api/admin/email-groups/999999/members",
        ),
        (
            reqwest::Method::DELETE,
            "/api/admin/email-groups/999999/members/test",
        ),
    ] {
        let write = |cookie: &str, csrf: &str| {
            live.http.request(method.clone(), format!("{}{path}", live.base))
                .header("cookie", cookie)
                .header("origin", origin)
                .header("x-mailrs-admin-csrf", csrf)
                .json(&serde_json::json!({"address":"quota@east.test","name":"Group","domain":"east.test","permissions":[]}))
                .send()
        };
        assert_eq!(
            write(delegate, delegated_proof).await.unwrap().status(),
            403,
            "{path}"
        );
        assert_eq!(write(owner, "").await.unwrap().status(), 403, "{path}");
        assert_eq!(write(owner, proof).await.unwrap().status(), 503, "{path}");
    }
    assert_eq!(read().await.unwrap().status(), 503);
    db.set(AUDIT_LOG_COUNTER, &counter).unwrap();
    let rows: Value = read()
        .await
        .unwrap()
        .error_for_status()
        .unwrap()
        .json()
        .await
        .unwrap();
    assert_eq!(rows, serde_json::json!([row]));
    assert!(
        live.audit_facts("mask.submissions_read")
            .iter()
            .any(|fact| fact["actor"] == *actor && fact["detail"] == "rows=1")
    );
}
