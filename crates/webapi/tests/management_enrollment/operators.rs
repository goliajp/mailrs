//! A second administrator: listed, scoped to management, revocable, and
//! retired for good.

use base64::{Engine, engine::general_purpose::URL_SAFE_NO_PAD};
use mailrs_core_sidestate::installation::enrollment::issue;

use super::http;
use crate::live::Live;
use crate::management::{cookie, enroll_named, pending_assertion, sign_in};

pub(super) async fn check(
    live: &Live,
    origin: &str,
    db: &mut kevy_client::Connection,
    founding_id: &str,
    owner_cookie: &str,
) {
    let start = |origin: &str, grant: &str| http::start(live, origin, grant);
    let second =
        mailrs_core_sidestate::installation::administrators::create(db, "Operator.Two").unwrap();
    assert_ne!(second.id, founding_id);
    assert_eq!(
        mailrs_core_sidestate::installation::administrators::create(db, "OPERATOR.TWO")
            .unwrap()
            .id,
        second.id
    );
    let grant = URL_SAFE_NO_PAD.encode([9; 32]);
    issue(db, "operator.two", &grant).unwrap();
    assert_eq!(start(origin, &grant).await.unwrap().status(), 403);
    let mut second_key = enroll_named(live, origin, "operator.two", &second.id, &grant).await;
    let login = sign_in(live, &mut second_key, origin, "operator.two").await;
    assert_eq!(login.status(), 204);
    let second_cookie = cookie(&login, "__Host-mailrs_admin");
    let get = |cookie: &str, route: &str| http::get(live, route, cookie);
    let me: serde_json::Value = get(&second_cookie, "/api/management/session")
        .await
        .unwrap()
        .json()
        .await
        .unwrap();
    assert_eq!(me["id"], second.id);
    let directory: serde_json::Value = get(owner_cookie, "/api/management/administrators")
        .await
        .unwrap()
        .error_for_status()
        .unwrap()
        .json()
        .await
        .unwrap();
    let rows = directory["items"].as_array().unwrap();
    assert_eq!(rows.len(), 2);
    assert_eq!(rows[0]["id"], second.id);
    assert_eq!(rows[1]["id"], founding_id);
    assert_eq!(
        get("", "/api/management/administrators")
            .await
            .unwrap()
            .status(),
        401
    );
    assert_eq!(
        get(&second_cookie, "/api/admin/domains")
            .await
            .unwrap()
            .status(),
        200
    );
    assert_eq!(
        get(&second_cookie, "/api/auth/me").await.unwrap().status(),
        401
    );
    let revoked = live
        .http
        .post(format!("{}/api/management/sessions/revoke", live.base))
        .header("origin", origin)
        .header("cookie", &second_cookie)
        .header("x-mailrs-admin-csrf", me["csrf_token"].as_str().unwrap())
        .send()
        .await
        .unwrap();
    assert_eq!(revoked.status(), 204);
    assert_eq!(
        get(&second_cookie, "/api/admin/domains")
            .await
            .unwrap()
            .status(),
        401
    );
    assert_eq!(
        get(owner_cookie, "/api/admin/domains")
            .await
            .unwrap()
            .status(),
        200
    );
    let signed = sign_in(live, &mut second_key, origin, "operator.two").await;
    assert_eq!(signed.status(), 204);
    let retired_session = cookie(&signed, "__Host-mailrs_admin");
    let unfinished = pending_assertion(live, &mut second_key, origin, "operator.two").await;
    use mailrs_core_sidestate::installation::administrators::{create, retire};
    assert!(retire(db, "test.owner", founding_id).is_err());
    assert!(retire(db, "operator.two", founding_id).is_err());
    retire(db, "OPERATOR.TWO", &second.id).unwrap();
    assert_eq!(
        get(&retired_session, "/api/admin/domains")
            .await
            .unwrap()
            .status(),
        401
    );
    let rebound = create(db, "operator.two").unwrap();
    assert_ne!(rebound.id, second.id);
    assert!(retire(db, "operator.two", &second.id).is_err());
    let fresh_grant = URL_SAFE_NO_PAD.encode([10; 32]);
    issue(db, "operator.two", &fresh_grant).unwrap();
    let mut fresh_key = enroll_named(live, origin, "operator.two", &rebound.id, &fresh_grant).await;
    assert_eq!(unfinished.send().await.unwrap().status(), 401);
    assert_eq!(
        get(&retired_session, "/api/admin/domains")
            .await
            .unwrap()
            .status(),
        401
    );
    assert_eq!(
        sign_in(live, &mut fresh_key, origin, "operator.two")
            .await
            .status(),
        204
    );
    assert_eq!(
        get(owner_cookie, "/api/admin/domains")
            .await
            .unwrap()
            .status(),
        200
    );
}
