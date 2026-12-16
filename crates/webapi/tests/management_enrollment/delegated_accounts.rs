//! Mailboxes under a domain scope: created and edited inside it, the
//! protected fields and other domains refused.

use serde_json::{Value, json};

use super::delegation::Delegate;
use super::http;

pub(super) async fn check(d: &Delegate<'_>) {
    let (live, origin, owner_cookie) = (d.live, d.origin, d.owner_cookie);
    let owner_csrf = d.owner_csrf.as_str();
    let (cookie, csrf, id) = (d.cookie.clone(), d.csrf.as_str(), d.id.as_str());
    let get = |path: &str, cookie: &str| http::get(live, path, cookie);
    let post = |path: &str, cookie: &str, proof: &str, body: Value| {
        http::post(live, origin, path, cookie, proof, body)
    };
    let create_mailbox = |address: &str| {
        json!({
            "address": address, "display_name":"Created by regional", "password":"a long enough passphrase 17",
        })
    };
    for (address, session, proof, status) in [
        ("staff@private.test", &cookie[..], csrf, 403),
        ("staff@unhosted.test", owner_cookie, owner_csrf, 422),
        ("staff@east.test", &cookie[..], "", 403),
        ("Staff@East.Test", &cookie[..], csrf, 204),
        ("staff@east.test", &cookie[..], csrf, 409),
    ] {
        assert_eq!(
            post(
                "/api/admin/accounts",
                session,
                proof,
                create_mailbox(address)
            )
            .await
            .unwrap()
            .status(),
            status
        );
    }
    assert!(live.core.login_active("staff@east.test").await.unwrap());
    let entries = live.audit_facts("account.create");
    let matching: Vec<_> = entries
        .iter()
        .filter(|row| row["target"] == "staff@east.test")
        .collect();
    assert_eq!(matching.len(), 1);
    assert_eq!(matching[0]["actor"], id);
    live.add_account("quota@east.test", "pw").await;
    live.add_account("unlisted@private.test", "pw").await;
    live.core
        .set_recovery_email(
            "quota@east.test",
            &mailrs_core_api::method::admin::UpdateRecoveryEmailRequest {
                recovery_email: "private-recovery@external.test".into(),
            },
        )
        .await
        .unwrap();
    let rename = json!({"display_name":"Regional update"});
    let protected =
        json!({"display_name":"Instance update","recovery_email":"private-recovery@external.test"});
    for (address, session, proof, body, expected) in [
        (
            "unlisted@private.test",
            &cookie[..],
            csrf,
            rename.clone(),
            403,
        ),
        ("quota@east.test", &cookie[..], "", rename.clone(), 403),
        ("quota@east.test", &cookie[..], csrf, rename, 204),
        ("quota@east.test", &cookie[..], csrf, protected.clone(), 403),
        ("quota@east.test", owner_cookie, owner_csrf, protected, 204),
    ] {
        let response = live
            .http
            .put(format!("{}/api/admin/accounts/{address}", live.base))
            .header("cookie", session)
            .header("origin", origin)
            .header("x-mailrs-admin-csrf", proof)
            .json(&body)
            .send()
            .await
            .unwrap();
        assert_eq!(response.status(), expected);
        if expected == 403 && proof == csrf && address == "quota@east.test" {
            assert_eq!(
                live.core
                    .get_account_with_hash(address)
                    .await
                    .unwrap()
                    .public
                    .display_name,
                "Regional update"
            );
        }
    }
    let edits = live.audit_facts("account.update");
    assert!(
        edits
            .iter()
            .any(|row| row["actor"] == id && row["target"] == "quota@east.test")
    );
    assert!(
        !serde_json::to_string(&edits)
            .unwrap()
            .contains("private-recovery@external.test")
    );
    let reset = "/api/admin/accounts/quota%40east.test/password";
    assert_eq!(
        post(
            reset,
            &cookie,
            csrf,
            json!({"password":"long enough example password"})
        )
        .await
        .unwrap()
        .status(),
        403
    );
    assert_eq!(
        get("/api/admin/accounts/quota%40east.test/agent-keys", &cookie)
            .await
            .unwrap()
            .status(),
        403
    );
    for (method, path) in [
        (
            reqwest::Method::DELETE,
            "/api/admin/accounts/quota%40east.test",
        ),
        (
            reqwest::Method::POST,
            "/api/admin/accounts/quota%40east.test/restore",
        ),
    ] {
        assert_eq!(
            live.http
                .request(method, format!("{}{path}", live.base))
                .header("cookie", &cookie)
                .header("origin", origin)
                .header("x-mailrs-admin-csrf", csrf)
                .send()
                .await
                .unwrap()
                .status(),
            403
        );
    }
    let groups = "/api/admin/accounts/quota%40east.test/groups";
    assert_eq!(get(groups, &cookie).await.unwrap().status(), 403);
    assert_eq!(
        get(groups, owner_cookie)
            .await
            .unwrap()
            .json::<serde_json::Value>()
            .await
            .unwrap(),
        json!({"groups":[]})
    );
    assert_eq!(
        get(
            "/api/admin/accounts/missing%40east.test/groups",
            owner_cookie
        )
        .await
        .unwrap()
        .status(),
        404
    );
}
