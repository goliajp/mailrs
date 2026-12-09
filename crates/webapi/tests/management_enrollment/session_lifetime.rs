//! A management session ages into reauthentication, obeys its absolute
//! lifetime, and ends on logout or revocation without touching the mailbox.

use serde_json::json;
use webauthn_authenticator_rs::softpasskey::SoftPasskey;

use super::http;
use super::session::Signed;
use crate::live::Live;
use crate::management::{cookie, pending_assertion, sign_in};

pub(super) async fn check(
    live: &Live,
    authenticator: &mut SoftPasskey,
    origin: &str,
    db: &mut kevy_client::Connection,
    signed: Signed,
) {
    let Signed {
        management,
        mailbox,
        both,
        token,
        csrf,
    } = signed;
    let csrf = csrf.as_str();
    let get = |path: &str, cookie: &str| http::get(live, path, cookie);
    let domain = "managed.example.test";
    let add = |source: &str, proof: &str| http::add_domain(live, source, &both, proof, domain);
    let logout = |from: &str, csrf: &str| {
        live.http
            .post(format!("{}/api/management/logout", live.base))
            .header("cookie", &both)
            .header("origin", from)
            .header("x-mailrs-admin-csrf", csrf)
            .send()
    };
    // Advance the stored sign-in time without waiting ten minutes. The
    // session still reads the directory, but another mutation needs a passkey.
    use sha2::{Digest, Sha256};
    let (_, secret) = management.split_once('=').unwrap();
    let key = format!(
        "management:v3:session:{}",
        hex::encode(Sha256::digest(secret))
    );
    let mut aged: serde_json::Value =
        serde_json::from_slice(&db.get(key.as_bytes()).unwrap().unwrap()).unwrap();
    aged["authenticated_at"] = (chrono::Utc::now().timestamp() - 601).into();
    db.set_with_ttl(
        key.as_bytes(),
        &serde_json::to_vec(&aged).unwrap(),
        std::time::Duration::from_secs(60),
    )
    .unwrap();
    assert_eq!(
        get("/api/admin/domains", &both).await.unwrap().status(),
        200
    );
    assert_eq!(
        get("/api/admin/audit-log", &both).await.unwrap().status(),
        200
    );
    for path in [
        "/api/admin/accounts/quota%40east.test/agent-keys",
        "/api/admin/audit-log/export",
        "/api/admin/masked-submissions",
        "/api/admin/export?user=reader%40east.test",
        "/api/admin/shared/1/1/deleted-notes/1",
        "/api/admin/fraud/rules/burner-domain-outreach/triggers",
    ] {
        let response = get(path, &both).await.unwrap();
        assert_eq!(response.status(), 403);
        assert_eq!(
            response.json::<serde_json::Value>().await.unwrap()["error"],
            "management_reauthentication_required"
        );
    }
    let control = live
        .http
        .post(format!("{}/api/admin/ops/maintenance", live.base))
        .header("cookie", &management)
        .header("origin", origin)
        .header("x-mailrs-admin-csrf", csrf)
        .json(&json!({"action":"start","for_secs":60,"reason":"rehearsal"}))
        .send()
        .await
        .unwrap();
    assert_eq!(control.status(), 403);
    assert_eq!(
        control.json::<serde_json::Value>().await.unwrap()["error"],
        "management_reauthentication_required"
    );
    let refused = add(origin, csrf).await.unwrap();
    assert_eq!(refused.status(), 403);
    assert_eq!(
        refused.json::<serde_json::Value>().await.unwrap()["error"],
        "management_reauthentication_required"
    );

    assert_eq!(
        logout("https://elsewhere.example.test", csrf)
            .await
            .unwrap()
            .status(),
        403
    );
    assert_eq!(logout(origin, "wrong").await.unwrap().status(), 403);
    // A retained or restored session record must still obey the absolute lifetime.
    for timestamp in [
        chrono::Utc::now().timestamp() - 1800,
        chrono::Utc::now().timestamp() + 600,
    ] {
        aged["authenticated_at"] = timestamp.into();
        db.set(key.as_bytes(), &serde_json::to_vec(&aged).unwrap())
            .unwrap();
        assert_eq!(
            get("/api/management/session", &both)
                .await
                .unwrap()
                .status(),
            401
        );
        assert_eq!(
            get("/api/admin/domains", &both).await.unwrap().status(),
            401
        );
        assert_eq!(add(origin, csrf).await.unwrap().status(), 401);
        assert_eq!(get("/api/auth/me", &both).await.unwrap().status(), 200);
    }
    assert_eq!(logout(origin, csrf).await.unwrap().status(), 204);
    assert_eq!(
        get("/api/management/session", &both)
            .await
            .unwrap()
            .status(),
        401
    );
    assert_eq!(get("/api/auth/me", &both).await.unwrap().status(), 200);

    let result = sign_in(live, authenticator, origin, "test.owner").await;
    assert_eq!(result.status(), 204);
    let management = cookie(&result, "__Host-mailrs_admin");
    let other = sign_in(live, authenticator, origin, "test.owner").await;
    let other = cookie(&other, "__Host-mailrs_admin");
    use mailrs_core_sidestate::installation::login::revoke_sessions;
    assert!(revoke_sessions(db, "other.owner").is_err());
    assert_eq!(
        get("/api/management/session", &management)
            .await
            .unwrap()
            .status(),
        200
    );
    let pending = pending_assertion(live, authenticator, origin, "test.owner").await;
    revoke_sessions(db, "test.owner").unwrap();
    assert_eq!(pending.send().await.unwrap().status(), 401);
    for revoked in [&management, &other] {
        assert_eq!(
            get("/api/admin/domains", revoked).await.unwrap().status(),
            401
        );
    }
    assert_eq!(get("/api/auth/me", &mailbox).await.unwrap().status(), 200);
    let result = sign_in(live, authenticator, origin, "test.owner").await;
    assert_eq!(result.status(), 204);
    let management = cookie(&result, "__Host-mailrs_admin");
    let (status, _) = live
        .call(reqwest::Method::POST, "/api/auth/logout", &token, None)
        .await;
    assert!((200..300).contains(&status));
    assert_eq!(get("/api/auth/me", &mailbox).await.unwrap().status(), 401);
    assert_eq!(
        get("/api/management/session", &management)
            .await
            .unwrap()
            .status(),
        200
    );
    let me: serde_json::Value = get("/api/management/session", &management)
        .await
        .unwrap()
        .json()
        .await
        .unwrap();
    let revoke = |source: &str, credential: &str, csrf: &str| {
        live.http
            .post(format!("{}/api/management/sessions/revoke", live.base))
            .header("origin", source)
            .header("cookie", credential)
            .header("x-mailrs-admin-csrf", csrf)
            .send()
    };
    let csrf = me["csrf_token"].as_str().unwrap();
    assert_eq!(revoke(origin, &mailbox, csrf).await.unwrap().status(), 401);
    assert_eq!(
        revoke(origin, &management, "wrong").await.unwrap().status(),
        403
    );
    assert_eq!(
        revoke("https://elsewhere.example.test", &management, csrf)
            .await
            .unwrap()
            .status(),
        403
    );
    assert_eq!(
        revoke(origin, &management, csrf).await.unwrap().status(),
        204
    );
    assert_eq!(
        get("/api/management/session", &management)
            .await
            .unwrap()
            .status(),
        401
    );
}
