//! A restore signs everyone out; a host recovery replaces the founder's
//! passkey and ends every session that the old one opened.

use base64::{Engine, engine::general_purpose::URL_SAFE_NO_PAD};
use serde_json::{Value, json};
use webauthn_l3::soft::SoftAuthenticator;

use super::http;
use crate::live::Live;
use crate::management::{
    authenticate, cookie, enroll_named, pending_assertion, register, sign_in, user_id,
};

/// The owner's session cookie, signed in with the replacement passkey.
pub(super) async fn check(
    live: &Live,
    origin: &str,
    db: &mut kevy_client::Connection,
    founding_id: &str,
    grant: &str,
    mut authenticator: SoftAuthenticator,
) -> String {
    let start = |origin: &str, grant: &str| http::start(live, origin, grant);
    let active = sign_in(live, &mut authenticator, origin, "test.owner").await;
    let old_session = cookie(&active, "__Host-mailrs_admin");
    let pending = pending_assertion(live, &mut authenticator, origin, "test.owner").await;
    // The restore hook runs with Web stopped. Even a backup containing
    // valid cookies and an unfinished assertion must require a fresh login.
    mailrs_core_sidestate::installation::login::after_restore(db).unwrap();
    assert_eq!(
        live.http
            .get(format!("{}/api/management/session", live.base))
            .header("cookie", &old_session)
            .send()
            .await
            .unwrap()
            .status(),
        401
    );
    assert_eq!(pending.send().await.unwrap().status(), 401);
    assert_eq!(
        live.http
            .post(format!("{}/api/management/login/start", live.base))
            .header("origin", origin)
            .json(&json!({"username":"test.owner"}))
            .send()
            .await
            .unwrap()
            .status(),
        401
    );
    let restored_grant = URL_SAFE_NO_PAD.encode([12; 32]);
    mailrs_core_sidestate::installation::enrollment::recover(db, "test.owner", &restored_grant)
        .unwrap();
    let mut authenticator =
        enroll_named(live, origin, "test.owner", founding_id, &restored_grant).await;
    let active = sign_in(live, &mut authenticator, origin, "test.owner").await;
    assert_eq!(active.status(), 204);
    let old_session = cookie(&active, "__Host-mailrs_admin");
    let pending = pending_assertion(live, &mut authenticator, origin, "test.owner").await;
    let recovery_grant = URL_SAFE_NO_PAD.encode([8; 32]);
    use mailrs_core_sidestate::installation::enrollment::recover;
    assert!(recover(db, "wrong.owner", &recovery_grant).is_err());
    assert!(recover(db, "test.owner", "malformed").is_err());
    assert_eq!(
        live.http
            .get(format!("{}/api/management/session", live.base))
            .header("cookie", &old_session)
            .send()
            .await
            .unwrap()
            .status(),
        200
    );
    recover(db, "test.owner", &recovery_grant).unwrap();
    let events = db
        .lrange(mailrs_core_sidestate::keys::admin::AUDIT_LOG, 0, 0)
        .unwrap();
    let [raw] = events.as_slice() else {
        panic!("expected the host recovery audit event")
    };
    let fact: mailrs_core_sidestate::families::audit::AuditFact =
        serde_json::from_slice(raw).unwrap();
    assert_eq!(fact.action, "management.factor.recover");
    assert_eq!(fact.actor, "installation-owner");
    assert_eq!(fact.target, founding_id);
    assert!(!String::from_utf8_lossy(raw).contains(&recovery_grant));
    assert_eq!(
        live.http
            .get(format!("{}/api/admin/domains", live.base))
            .header("cookie", &old_session)
            .send()
            .await
            .unwrap()
            .status(),
        401
    );
    assert_eq!(pending.send().await.unwrap().status(), 401);
    assert_eq!(start(origin, grant).await.unwrap().status(), 403);
    let response = start(origin, &recovery_grant).await.unwrap();
    assert_eq!(response.status(), 200);
    let options: Value = response.json().await.unwrap();
    assert_eq!(
        user_id(&options),
        URL_SAFE_NO_PAD.decode(founding_id).unwrap()
    );
    let mut replacement = SoftAuthenticator::new(origin);
    let credential = register(&mut replacement, &options);
    let response = live
        .http
        .post(format!("{}/api/management/enrollment/finish", live.base))
        .header("origin", origin)
        .json(&json!({"username":"test.owner","credential":credential}))
        .send()
        .await
        .unwrap();
    assert_eq!(response.status(), 204);
    assert_eq!(start(origin, &recovery_grant).await.unwrap().status(), 403);
    assert_eq!(
        live.http
            .get(format!("{}/api/management/session", live.base))
            .header("cookie", &old_session)
            .send()
            .await
            .unwrap()
            .status(),
        401
    );
    let challenge = live
        .http
        .post(format!("{}/api/management/login/start", live.base))
        .header("origin", origin)
        .json(&json!({"username":"test.owner"}))
        .send()
        .await
        .unwrap();
    assert_eq!(challenge.status(), 200);
    assert!(authenticate(&mut authenticator, &challenge.json().await.unwrap()).is_err());
    let owner_login = sign_in(live, &mut replacement, origin, "test.owner").await;
    assert_eq!(owner_login.status(), 204);
    cookie(&owner_login, "__Host-mailrs_admin")
}
