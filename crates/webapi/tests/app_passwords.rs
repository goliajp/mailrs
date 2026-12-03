//! App passwords end to end through webapi: made only after a recent
//! password confirmation and shown once; a calendar client signs in with
//! one; an account set to app passwords only refuses its own password there
//! and says where to make one; the administrator's count tells the two
//! apart; a revoked one stops working.

mod live;
#[path = "live/management.rs"]
mod management;
#[path = "live/operator.rs"]
mod operator;

use reqwest::{Method, StatusCode};
use serde_json::json;

const ADMIN: &str = "admin@example.test";
const BOB: &str = "bob@example.test";

async fn propfind(live: &live::Live, user: &str, pass: &str) -> reqwest::Response {
    live.http
        .request(
            Method::from_bytes(b"PROPFIND").expect("method"),
            format!("{}/dav/", live.base),
        )
        .header("depth", "0")
        .basic_auth(user, Some(pass))
        .send()
        .await
        .expect("request")
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn an_app_password_signs_a_mail_app_in_and_can_be_required() {
    let (_server, store) = mailrs_test_docker::kevy::kevy_server().await;
    // SAFETY: the only test in this binary, before anything reads kevy
    unsafe {
        std::env::set_var("MAILRS_KEVY_URL", &store);
        std::env::set_var("MAILRS_ADMIN_ORIGIN", operator::ORIGIN);
        std::env::set_var("MAILRS_HOSTNAME", "mail.example.test");
        std::env::set_var(
            "MAILRS_PUBLIC_BASE_URL",
            "https://web.example.test:8443/team/",
        );
    }
    let live = live::start(&store).await;
    for who in [ADMIN, BOB] {
        live.add_account(who, "pw").await;
    }
    live.make_super(ADMIN);
    let admin = live.login(ADMIN, "pw").await;
    let bob = live.login(BOB, "pw").await;

    // made only after confirming the password
    let ask = json!({ "name": "Thunderbird" });
    let (status, got) = live
        .call(
            Method::POST,
            "/api/auth/app-passwords",
            &bob,
            Some(ask.clone()),
        )
        .await;
    assert_eq!(
        (status, got["error"].as_str()),
        (403, Some("confirm_required"))
    );
    live.confirm(&bob, "pw").await;
    let (status, made) = live
        .call(Method::POST, "/api/auth/app-passwords", &bob, Some(ask))
        .await;
    assert_eq!(status, 201, "{made}");
    let password = made["password"].as_str().expect("the password").to_string();
    assert_eq!(password.len(), 16);
    let (status, listed) = live
        .call(Method::GET, "/api/auth/app-passwords", &bob, None)
        .await;
    assert_eq!(status, 200);
    assert_eq!(listed.as_array().map(Vec::len), Some(1));
    assert_eq!(listed[0]["name"], "Thunderbird");
    assert!(
        !listed.to_string().contains(&password),
        "listed with its password"
    );

    for scope in ["mail:read", "mail:write", "admin"] {
        let (status, issued) = live
            .call(
                Method::POST,
                "/api/agent/keys",
                &bob,
                Some(json!({"name":"automation","scopes":[scope]})),
            )
            .await;
        assert_eq!(status, 200);
        let key = issued["secret"].as_str().unwrap();
        for (method, path) in [
            (Method::GET, "/api/auth/app-passwords"),
            (
                Method::DELETE,
                &format!(
                    "/api/auth/app-passwords/{}",
                    listed[0]["id"].as_str().unwrap()
                ),
            ),
            (Method::POST, "/api/auth/app-passwords/revoke-all"),
            (Method::GET, "/api/auth/sessions"),
            (Method::POST, "/api/auth/sessions/end-others"),
            (Method::GET, "/api/auth/recovery-email"),
        ] {
            let (status, response) = live.call(method, path, key, None).await;
            assert_eq!(
                (status, response["error"].as_str()),
                (403, Some("agent_key_not_allowed")),
                "{scope} {path}"
            );
        }
    }

    // both work while the account allows its own password
    assert_eq!(
        propfind(&live, BOB, &password).await.status(),
        StatusCode::MULTI_STATUS
    );
    assert_eq!(
        propfind(&live, BOB, "pw").await.status(),
        StatusCode::MULTI_STATUS
    );

    // the administrator sees which was used
    let (status, _) = live
        .call(Method::GET, "/api/admin/protocol-logins", &admin, None)
        .await;
    assert_eq!(status, 401);
    let operator = operator::operator(&live, &store).await;
    let usage: serde_json::Value = live
        .http
        .get(format!("{}/api/admin/protocol-logins", live.base))
        .header("cookie", &operator.cookie)
        .send()
        .await
        .unwrap()
        .error_for_status()
        .unwrap()
        .json()
        .await
        .unwrap();
    let row = usage["items"]
        .as_array()
        .expect("items")
        .iter()
        .find(|r| r["account"] == BOB && r["channel"] == "dav")
        .expect("bob's DAV sign-ins")
        .clone();
    assert!(row["app_password_logins"].as_u64() >= Some(1));
    assert!(row["password_logins"].as_u64() >= Some(1));
    assert_eq!(usage["default"], "allow");
    assert_eq!(usage["policies"][BOB], "inherit");

    // set to app passwords only: the account password is refused there, and
    // the reply says where to make one; the app password still works
    let path = "/api/admin/accounts/bob%40example.test/protocol-password";
    let (status, _) = live
        .call(
            Method::PUT,
            path,
            &admin,
            Some(json!({ "policy": "app-only" })),
        )
        .await;
    assert_eq!(status, 401);
    assert_eq!(
        operator
            .request(&live, Method::PUT, path)
            .json(&json!({"policy":"off"}))
            .send()
            .await
            .unwrap()
            .status(),
        400
    );
    assert_eq!(
        operator
            .request(&live, Method::PUT, path)
            .json(&json!({"policy":"app-only"}))
            .send()
            .await
            .unwrap()
            .status(),
        204
    );
    let mut db = kevy_client::Connection::connect(&store).unwrap();
    let audit = mailrs_core_sidestate::keys::admin::AUDIT_LOG;
    let rows = db.lrange(audit, 0, -1).unwrap();
    let owner = mailrs_core_sidestate::installation::load(&mut db).unwrap();
    let facts: Vec<mailrs_core_sidestate::families::audit::AuditFact> = rows
        .iter()
        .map(|row| serde_json::from_slice(row).unwrap())
        .filter(|f: &mailrs_core_sidestate::families::audit::AuditFact| {
            f.action == "app_password.policy"
        })
        .collect();
    assert_eq!(facts.len(), 1);
    assert_eq!(facts[0].actor, owner.founding_admin_id);
    assert_eq!(facts[0].target, BOB);
    assert_eq!(facts[0].detail, "app-only");
    // A damaged audit log must not allow the password restriction to be lifted.
    db.set(audit, b"unavailable").unwrap();
    assert!(
        operator
            .request(&live, Method::PUT, path)
            .json(&json!({"policy":"allow"}))
            .send()
            .await
            .unwrap()
            .status()
            .is_server_error()
    );
    assert_eq!(
        mailrs_auth_guard::app_passwords::policy(&mut db, BOB).unwrap(),
        mailrs_auth_guard::app_passwords::Policy::AppOnly
    );
    db.del(&[audit]).unwrap();
    for row in rows.iter().rev() {
        db.lpush(audit, &[row.as_slice()]).unwrap();
    }
    let refused = propfind(&live, BOB, "pw").await;
    assert_eq!(refused.status(), StatusCode::UNAUTHORIZED);
    assert!(
        refused
            .text()
            .await
            .unwrap()
            .contains("https://web.example.test:8443/team/settings?tab=security")
    );
    assert_eq!(
        propfind(&live, BOB, &password).await.status(),
        StatusCode::MULTI_STATUS
    );
    // the web client is not a mail app: its own password still signs in
    live.login(BOB, "pw").await;

    // revoked, it stops working
    let id = listed[0]["id"].as_str().expect("id");
    let (status, _) = live
        .call(
            Method::DELETE,
            &format!("/api/auth/app-passwords/{id}"),
            &bob,
            None,
        )
        .await;
    assert_eq!(status, 204);
    assert_eq!(
        propfind(&live, BOB, &password).await.status(),
        StatusCode::UNAUTHORIZED
    );
    let (status, _) = live
        .call(
            Method::DELETE,
            &format!("/api/auth/app-passwords/{id}"),
            &bob,
            None,
        )
        .await;
    assert_eq!(status, 404);
}
