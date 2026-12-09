//! A management session beside a mailbox session: the two never stand in
//! for each other, and every domain change is audited first.

use mailrs_core_sidestate::keys::admin::AUDIT_LOG_NAME;
use serde_json::json;
use webauthn_authenticator_rs::softpasskey::SoftPasskey;

use super::http;
use crate::live::Live;
use crate::management::{cookie, sign_in};

/// The sessions the lifetime checks continue with.
pub(super) struct Signed {
    pub(super) management: String,
    pub(super) mailbox: String,
    pub(super) both: String,
    pub(super) token: String,
    pub(super) csrf: String,
}

pub(super) async fn check(
    live: &Live,
    authenticator: &mut SoftPasskey,
    origin: &str,
    db: &mut kevy_client::Connection,
) -> Signed {
    assert_eq!(
        sign_in(live, authenticator, origin, "another")
            .await
            .status(),
        401
    );
    let result = sign_in(live, authenticator, origin, "test.owner").await;
    assert_eq!(result.status(), 204);
    let management = cookie(&result, "__Host-mailrs_admin");
    let get = |path: &str, cookie: &str| http::get(live, path, cookie);
    assert_eq!(
        get("/api/auth/me", &management).await.unwrap().status(),
        401
    );
    live.add_account("owner@example.test", "pw").await;
    let token = live.login("owner@example.test", "pw").await;
    let mailbox = format!("mailrs_session={token}");
    assert_eq!(get("/api/queue", &mailbox).await.unwrap().status(), 401);
    {
        use mailrs_core_sidestate::families::outbound::{
            INFLIGHT, PENDING_IDX, RETRY_IDX, SUPPRESSION,
        };
        db.lpush(PENDING_IDX, &[b"1"]).unwrap();
        db.zadd(RETRY_IDX, &[(5.0, b"2".as_slice())]).unwrap();
        db.lpush(INFLIGHT, &[b"3"]).unwrap();
        db.sadd(SUPPRESSION, &[b"one@example.test"]).unwrap();
        let counts = get("/api/queue", &management).await.unwrap();
        assert_eq!(counts.status(), 200);
        assert_eq!(
            counts.json::<serde_json::Value>().await.unwrap(),
            json!({"pending":2,"inflight":1,"suppression":1})
        );
        db.set(INFLIGHT, b"wrong store type").unwrap();
        assert_eq!(get("/api/queue", &management).await.unwrap().status(), 500);
        db.del(&[PENDING_IDX, RETRY_IDX, INFLIGHT, SUPPRESSION])
            .unwrap();
    }
    assert_eq!(
        get("/api/management/session", &mailbox)
            .await
            .unwrap()
            .status(),
        401
    );
    for path in ["/api/admin/audit-log", "/api/admin/audit-log/export"] {
        assert_eq!(get(path, &mailbox).await.unwrap().status(), 401);
        let reply = get(path, &management).await.unwrap();
        assert_eq!(reply.status(), 200);
        let facts = reply.json::<serde_json::Value>().await.unwrap();
        assert!(!facts["items"].as_array().unwrap().is_empty());
    }
    let empty = get(
        "/api/admin/audit-log?limit=0&action=management",
        &management,
    )
    .await
    .unwrap()
    .json::<serde_json::Value>()
    .await
    .unwrap();
    assert_eq!(empty["items"], json!([]));
    assert_eq!(
        get("/api/admin/auth-events", &mailbox)
            .await
            .unwrap()
            .status(),
        401
    );
    let signins = get(
        "/api/admin/auth-events?account=owner%40example.test",
        &management,
    )
    .await
    .unwrap();
    assert_eq!(signins.status(), 200);
    let signins = signins.json::<serde_json::Value>().await.unwrap();
    let rows = signins["items"].as_array().unwrap();
    assert!(!rows.is_empty());
    assert!(
        rows.iter()
            .all(|row| row["account"] == "owner@example.test")
    );
    let both = format!("{mailbox}; {management}");
    let admin: serde_json::Value = get("/api/management/session", &both)
        .await
        .unwrap()
        .json()
        .await
        .unwrap();
    assert_eq!(admin["username"], "test.owner");
    let exported = get("/api/admin/audit-log?action=audit.export", &management)
        .await
        .unwrap()
        .json::<serde_json::Value>()
        .await
        .unwrap();
    let exports = exported["items"].as_array().unwrap();
    assert_eq!(exports.len(), 1);
    assert_eq!(exports[0]["actor"], admin["id"]);
    assert_eq!(exports[0]["target"], AUDIT_LOG_NAME);
    let csrf = admin["csrf_token"].as_str().unwrap();
    assert_eq!(
        get("/api/admin/domains", &mailbox).await.unwrap().status(),
        401
    );
    assert_eq!(
        get("/api/admin/domains", &management)
            .await
            .unwrap()
            .status(),
        200
    );
    let domain = "managed.example.test";
    let add = |source: &str, proof: &str| http::add_domain(live, source, &both, proof, domain);
    assert_eq!(
        add("https://other.example.test", csrf)
            .await
            .unwrap()
            .status(),
        403
    );
    assert_eq!(add(origin, "wrong").await.unwrap().status(), 403);
    use mailrs_core_sidestate::keys::admin::AUDIT_LOG_COUNTER;
    let counter = db.get(AUDIT_LOG_COUNTER).unwrap().unwrap();
    db.set(AUDIT_LOG_COUNTER, b"invalid counter").unwrap();
    assert_eq!(add(origin, csrf).await.unwrap().status(), 503);
    let hosted = live.core.list_domains().await.unwrap();
    assert!(!hosted.items.iter().any(|item| item.name == domain));
    db.set(AUDIT_LOG_COUNTER, &counter).unwrap();
    assert_eq!(add(origin, csrf).await.unwrap().status(), 204);
    let rows: serde_json::Value = get("/api/admin/domains", &both)
        .await
        .unwrap()
        .json()
        .await
        .unwrap();
    assert!(
        rows["items"]
            .as_array()
            .unwrap()
            .iter()
            .any(|r| r["name"] == domain)
    );
    let remove = || {
        live.http
            .delete(format!("{}/api/admin/domains/{domain}", live.base))
            .header("origin", origin)
            .header("cookie", &management)
            .header("x-mailrs-admin-csrf", csrf)
            .send()
    };
    let counter = db.get(AUDIT_LOG_COUNTER).unwrap().unwrap();
    db.set(AUDIT_LOG_COUNTER, b"invalid counter").unwrap();
    assert_eq!(remove().await.unwrap().status(), 503);
    let hosted = live.core.list_domains().await.unwrap();
    assert!(hosted.items.iter().any(|item| item.name == domain));
    db.set(AUDIT_LOG_COUNTER, &counter).unwrap();
    assert_eq!(remove().await.unwrap().status(), 204);
    // Both domain mutations are attributable to the immutable administrator,
    // including when the browser sends an ordinary mailbox cookie with them.
    let events = db
        .lrange(mailrs_core_sidestate::keys::admin::AUDIT_LOG, 0, 30)
        .unwrap();
    let actions: Vec<String> = events
        .iter()
        .map(|v| {
            serde_json::from_slice::<mailrs_core_sidestate::families::audit::AuditFact>(v).unwrap()
        })
        .filter(|fact| fact.target == domain && fact.actor == admin["id"].as_str().unwrap())
        .map(|fact| fact.action)
        .collect();
    assert_eq!(
        actions,
        [
            "domain.delete",
            "domain.delete.requested",
            "domain.create",
            "domain.create.requested"
        ]
    );
    let dns = live
        .http
        .post(format!("{}/api/admin/domains/{domain}/check", live.base))
        .header("cookie", &mailbox)
        .header("origin", origin)
        .send()
        .await
        .unwrap();
    assert_eq!(dns.status(), 401);
    for _ in 0..200 {
        mailrs_core_sidestate::families::audit::append(db, "test", "test.recent", "", "", 1)
            .unwrap();
    }
    for (query, count) in [("limit=4294967295", 200), ("action=audit.export", 0)] {
        let page = get(&format!("/api/admin/audit-log?{query}"), &both)
            .await
            .unwrap()
            .json::<serde_json::Value>()
            .await
            .unwrap();
        assert_eq!(page["items"].as_array().unwrap().len(), count);
    }
    let history = get("/api/admin/audit-log/export?action=audit.export", &both)
        .await
        .unwrap()
        .json::<serde_json::Value>()
        .await
        .unwrap();
    assert_eq!(history["items"][0]["actor"], admin["id"]);
    Signed {
        management,
        mailbox,
        both,
        token,
        csrf: csrf.to_string(),
    }
}
