//! Everything outside a domain scope is refused, including the
//! installation-wide views and every topic checked in its own module.

use serde_json::{Value, json};

use super::delegation::{DIRECTORY, Delegate};
use super::{
    delivery_reports, forwards, http, maintenance, mock, oauth_clients, recall, screening, send_as,
    services, sieve, suppressions, webhooks,
};

pub(super) async fn check(d: &Delegate<'_>) {
    let (live, origin, owner_cookie) = (d.live, d.origin, d.owner_cookie);
    let (owner, owner_csrf) = (&d.owner, d.owner_csrf.as_str());
    let (cookie, csrf) = (d.cookie.clone(), d.csrf.as_str());
    let get = |path: &str, cookie: &str| http::get(live, path, cookie);
    let post = |path: &str, cookie: &str, proof: &str, body: Value| {
        http::post(live, origin, path, cookie, proof, body)
    };
    let (directory, request) = (DIRECTORY, d.request.clone());
    assert_eq!(get(directory, &cookie).await.unwrap().status(), 403);
    assert_eq!(
        post(directory, &cookie, csrf, request)
            .await
            .unwrap()
            .status(),
        403
    );
    assert_eq!(
        post(
            "/api/admin/domains/private.test/check",
            &cookie,
            csrf,
            json!({})
        )
        .await
        .unwrap()
        .status(),
        403
    );
    assert_eq!(
        post(
            "/api/admin/domains",
            &cookie,
            csrf,
            json!({"name":"other.test"})
        )
        .await
        .unwrap()
        .status(),
        403
    );
    assert_eq!(
        live.http
            .delete(format!("{}/api/admin/domains/east.test", live.base))
            .header("origin", origin)
            .header("cookie", &cookie)
            .header("x-mailrs-admin-csrf", csrf)
            .send()
            .await
            .unwrap()
            .status(),
        403
    );
    assert_eq!(get("/api/auth/me", &cookie).await.unwrap().status(), 401);
    for path in [
        "/api/admin/flow",
        "/api/admin/push-stats?days=1",
        "/api/admin/rbl-status",
        "/api/admin/reputation",
        "/api/admin/spam-feedback-stats",
        "/api/admin/ownerless-threads",
        "/api/admin/mock",
        "/api/admin/masked-submissions",
        "/api/admin/export?user=reader%40east.test",
        "/api/admin/reports/pending",
        "/api/admin/dmarc/reports",
        "/api/admin/dmarc/sources?domain=east.test",
        "/api/admin/fraud/rules/burner-domain-outreach/triggers?days=1",
        "/api/queue",
    ] {
        assert_eq!(get(path, owner_cookie).await.unwrap().status(), 200);
        assert_eq!(get(path, &cookie).await.unwrap().status(), 403);
    }
    let missing_note = "/api/admin/shared/1/1/deleted-notes/1";
    assert_eq!(get(missing_note, owner_cookie).await.unwrap().status(), 404);
    assert_eq!(get(missing_note, &cookie).await.unwrap().status(), 403);
    let refused = live
        .http
        .delete(format!("{}/api/admin/ownerless-threads/sample", live.base))
        .header("origin", origin)
        .header("cookie", &cookie)
        .header("x-mailrs-admin-csrf", csrf)
        .send()
        .await
        .unwrap();
    assert_eq!(refused.status(), 403);
    let observations = "/api/admin/screening/observations";
    assert_eq!(get(observations, &cookie).await.unwrap().status(), 403);
    for path in [
        observations,
        "/api/admin/screening/hashes",
        "/api/admin/reports/sample/confirm",
        "/api/admin/reports/sample/dismiss",
    ] {
        assert_eq!(
            post(path, &cookie, csrf, json!({})).await.unwrap().status(),
            403
        );
        assert_eq!(
            post(path, owner_cookie, "", json!({}))
                .await
                .unwrap()
                .status(),
            403
        );
    }
    recall::check(
        live,
        origin,
        owner_cookie,
        owner_csrf,
        owner["id"].as_str().unwrap(),
        &cookie,
        csrf,
    )
    .await;
    services::check(
        live,
        origin,
        owner_cookie,
        owner_csrf,
        owner["id"].as_str().unwrap(),
        &cookie,
        csrf,
    )
    .await;
    for path in [
        "/api/admin/password-clear/preview",
        "/api/admin/password-clear",
    ] {
        let denied = live
            .http
            .post(format!("{}{path}", live.base))
            .header("cookie", &cookie)
            .header("origin", origin)
            .header("x-mailrs-admin-csrf", csrf)
            .json(&json!({"addresses":["reader@east.test"]}))
            .send()
            .await
            .unwrap();
        assert_eq!(denied.status(), 403);
    }
    mock::check(
        live,
        origin,
        owner_cookie,
        owner_csrf,
        &cookie,
        csrf,
        &owner["id"],
    )
    .await;
    maintenance::check(
        live,
        origin,
        owner_cookie,
        owner_csrf,
        &cookie,
        csrf,
        &owner["id"],
    )
    .await;
    forwards::check(
        live,
        origin,
        owner_cookie,
        owner_csrf,
        &cookie,
        &owner["id"],
    )
    .await;
    send_as::check(
        live,
        origin,
        owner_cookie,
        owner_csrf,
        &cookie,
        &owner["id"],
    )
    .await;
    sieve::check(live, origin, owner_cookie, owner_csrf, &cookie).await;
    webhooks::check(live, origin, owner_cookie, owner_csrf, &cookie, csrf).await;
    oauth_clients::check(live, origin, owner_cookie, owner_csrf, &cookie, csrf).await;
    suppressions::check(live, origin, owner_cookie, owner_csrf, &cookie, csrf).await;
    screening::check(
        live,
        origin,
        owner_cookie,
        owner_csrf,
        owner["id"].as_str().unwrap(),
    )
    .await;
    delivery_reports::check(live, owner_cookie).await;
    // An authorized read reaches the receiver cache; this fixture has no receiver.
    let dane = "/api/admin/dane/tlsa";
    assert_eq!(get(dane, owner_cookie).await.unwrap().status(), 503);
    assert_eq!(get(dane, "").await.unwrap().status(), 401);
    for path in [
        "/api/admin/dane/tlsa",
        "/api/admin/audit-log",
        "/api/admin/audit-log/export",
        "/api/admin/auth-events",
        "/api/admin/queues",
        "/api/admin/outbound/paused",
        "/api/admin/protocol-logins",
        "/api/admin/ops/state",
        "/api/admin/ops/history",
    ] {
        assert_eq!(get(path, &cookie).await.unwrap().status(), 403);
    }
}
