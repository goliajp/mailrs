//! First-factor registration against the real HTTP router and network store.
#[path = "management_enrollment/delivery_reports.rs"]
mod delivery_reports;
#[path = "management_enrollment/forwards.rs"]
mod forwards;
mod live;
#[path = "management_enrollment/maintenance.rs"]
mod maintenance;
#[path = "live/management.rs"]
mod management;
#[path = "management_enrollment/mock.rs"]
mod mock;
#[path = "management_enrollment/oauth_clients.rs"]
mod oauth_clients;
#[path = "management_enrollment/passkeys.rs"]
mod passkeys;
#[path = "management_enrollment/recall.rs"]
mod recall;
#[path = "management_enrollment/screening.rs"]
mod screening;
#[path = "management_enrollment/send_as.rs"]
mod send_as;
#[path = "management_enrollment/services.rs"]
mod services;
#[path = "management_enrollment/sieve.rs"]
mod sieve;
#[path = "management_enrollment/suppressions.rs"]
mod suppressions;
#[path = "management_enrollment/webhooks.rs"]
mod webhooks;
use management::{cookie, enroll_named, pending_assertion, sign_in};

use base64::{Engine, engine::general_purpose::URL_SAFE_NO_PAD};
use mailrs_core_sidestate::installation::{enrollment::issue, initialize};
use serde_json::json;
use webauthn_authenticator_rs::{prelude::*, softpasskey::SoftPasskey};

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn register_and_persist_a_founders_passkey_without_a_mailbox() {
    const ORIGIN: &str = "https://admin.example.test";
    let (_server, url) = mailrs_test_docker::kevy::kevy_server().await;
    let maildir = tempfile::tempdir().unwrap();
    std::fs::create_dir_all(maildir.path().join("maintenance.test/operator/new")).unwrap();
    std::fs::write(
        maildir.path().join("maintenance.test/operator/new/sample"),
        b"sample",
    )
    .unwrap();
    // This integration binary contains only this test.
    unsafe {
        std::env::set_var("MAILRS_ADMIN_ORIGIN", ORIGIN);
        std::env::set_var("MAILRS_MAILDIR", maildir.path());
        std::env::set_var("MAILRS_KEVY_URL", &url);
    }
    let live = live::start(&url).await;
    let mut db = kevy_client::Connection::connect(&url).unwrap();
    let admin = initialize(&mut db, "Test.Owner").unwrap();
    let grant = URL_SAFE_NO_PAD.encode([7; 32]);
    issue(&mut db, "test.owner", &grant).unwrap();
    let start = |origin: &str, grant: &str| {
        live.http
            .post(format!("{}/api/management/enrollment/start", live.base))
            .header("origin", origin)
            .json(&json!({"username":"Test.Owner", "grant":grant}))
            .send()
    };
    assert_eq!(
        start("https://mail.example.test", &grant)
            .await
            .unwrap()
            .status(),
        403
    );
    let response = start(ORIGIN, &grant).await.unwrap();
    assert_eq!(response.status(), 200);
    let challenge: CreationChallengeResponse = response.json().await.unwrap();
    assert_eq!(
        challenge.public_key.user.id.as_slice(),
        URL_SAFE_NO_PAD.decode(&admin.founding_admin_id).unwrap()
    );
    assert_eq!(start(ORIGIN, &grant).await.unwrap().status(), 403);
    let mut authenticator = SoftPasskey::new(true);
    let credential = authenticator
        .do_registration(Url::parse(ORIGIN).unwrap(), challenge)
        .unwrap();
    let finish = |origin: &str| {
        live.http
            .post(format!("{}/api/management/enrollment/finish", live.base))
            .header("origin", origin)
            .json(&json!({"username":"Test.Owner","credential":credential}))
            .send()
    };
    assert_eq!(
        finish("https://mail.example.test").await.unwrap().status(),
        403
    );
    let finished = finish(ORIGIN).await.unwrap();
    assert_eq!(finished.status(), 204);
    assert!(finished.headers().get("set-cookie").is_none());
    assert_eq!(finish(ORIGIN).await.unwrap().status(), 403);
    assert!(issue(&mut db, "test.owner", &grant).is_err());
    management_session(&live, &mut authenticator, ORIGIN, &mut db).await;
    let active = sign_in(&live, &mut authenticator, ORIGIN, "test.owner").await;
    let old_session = cookie(&active, "__Host-mailrs_admin");
    let pending = pending_assertion(&live, &mut authenticator, ORIGIN, "test.owner").await;
    // The restore hook runs with Web stopped. Even a backup containing
    // valid cookies and an unfinished assertion must require a fresh login.
    mailrs_core_sidestate::installation::login::after_restore(&mut db).unwrap();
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
            .header("origin", ORIGIN)
            .json(&json!({"username":"test.owner"}))
            .send()
            .await
            .unwrap()
            .status(),
        401
    );
    let restored_grant = URL_SAFE_NO_PAD.encode([12; 32]);
    mailrs_core_sidestate::installation::enrollment::recover(
        &mut db,
        "test.owner",
        &restored_grant,
    )
    .unwrap();
    let mut authenticator = enroll_named(
        &live,
        ORIGIN,
        "test.owner",
        &admin.founding_admin_id,
        &restored_grant,
    )
    .await;
    let active = sign_in(&live, &mut authenticator, ORIGIN, "test.owner").await;
    assert_eq!(active.status(), 204);
    let old_session = cookie(&active, "__Host-mailrs_admin");
    let pending = pending_assertion(&live, &mut authenticator, ORIGIN, "test.owner").await;
    let recovery_grant = URL_SAFE_NO_PAD.encode([8; 32]);
    use mailrs_core_sidestate::installation::enrollment::recover;
    assert!(recover(&mut db, "wrong.owner", &recovery_grant).is_err());
    assert!(recover(&mut db, "test.owner", "malformed").is_err());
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
    recover(&mut db, "test.owner", &recovery_grant).unwrap();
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
    assert_eq!(fact.target, admin.founding_admin_id);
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
    assert_eq!(start(ORIGIN, &grant).await.unwrap().status(), 403);
    let response = start(ORIGIN, &recovery_grant).await.unwrap();
    assert_eq!(response.status(), 200);
    let challenge: CreationChallengeResponse = response.json().await.unwrap();
    assert_eq!(
        challenge.public_key.user.id.as_slice(),
        URL_SAFE_NO_PAD.decode(&admin.founding_admin_id).unwrap()
    );
    let mut replacement = SoftPasskey::new(true);
    let credential = replacement
        .do_registration(Url::parse(ORIGIN).unwrap(), challenge)
        .unwrap();
    let response = live
        .http
        .post(format!("{}/api/management/enrollment/finish", live.base))
        .header("origin", ORIGIN)
        .json(&json!({"username":"test.owner","credential":credential}))
        .send()
        .await
        .unwrap();
    assert_eq!(response.status(), 204);
    assert_eq!(start(ORIGIN, &recovery_grant).await.unwrap().status(), 403);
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
        .header("origin", ORIGIN)
        .json(&json!({"username":"test.owner"}))
        .send()
        .await
        .unwrap();
    assert_eq!(challenge.status(), 200);
    assert!(
        authenticator
            .do_authentication(Url::parse(ORIGIN).unwrap(), challenge.json().await.unwrap())
            .is_err()
    );
    let owner_login = sign_in(&live, &mut replacement, ORIGIN, "test.owner").await;
    assert_eq!(owner_login.status(), 204);
    let owner_cookie = cookie(&owner_login, "__Host-mailrs_admin");
    passkeys::check(&live, ORIGIN, &owner_cookie).await;
    let second =
        mailrs_core_sidestate::installation::administrators::create(&mut db, "Operator.Two")
            .unwrap();
    assert_ne!(second.id, admin.founding_admin_id);
    assert_eq!(
        mailrs_core_sidestate::installation::administrators::create(&mut db, "OPERATOR.TWO")
            .unwrap()
            .id,
        second.id
    );
    let grant = URL_SAFE_NO_PAD.encode([9; 32]);
    issue(&mut db, "operator.two", &grant).unwrap();
    assert_eq!(start(ORIGIN, &grant).await.unwrap().status(), 403);
    let mut second_key = enroll_named(&live, ORIGIN, "operator.two", &second.id, &grant).await;
    let login = sign_in(&live, &mut second_key, ORIGIN, "operator.two").await;
    assert_eq!(login.status(), 204);
    let second_cookie = cookie(&login, "__Host-mailrs_admin");
    let get = |cookie: &str, route: &str| {
        live.http
            .get(format!("{}{route}", live.base))
            .header("cookie", cookie)
            .send()
    };
    let me: serde_json::Value = get(&second_cookie, "/api/management/session")
        .await
        .unwrap()
        .json()
        .await
        .unwrap();
    assert_eq!(me["id"], second.id);
    let directory: serde_json::Value = get(&owner_cookie, "/api/management/administrators")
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
    assert_eq!(rows[1]["id"], admin.founding_admin_id);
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
        .header("origin", ORIGIN)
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
        get(&owner_cookie, "/api/admin/domains")
            .await
            .unwrap()
            .status(),
        200
    );
    let signed = sign_in(&live, &mut second_key, ORIGIN, "operator.two").await;
    assert_eq!(signed.status(), 204);
    let retired_session = cookie(&signed, "__Host-mailrs_admin");
    let unfinished = pending_assertion(&live, &mut second_key, ORIGIN, "operator.two").await;
    use mailrs_core_sidestate::installation::administrators::{create, retire};
    assert!(retire(&mut db, "test.owner", &admin.founding_admin_id).is_err());
    assert!(retire(&mut db, "operator.two", &admin.founding_admin_id).is_err());
    retire(&mut db, "OPERATOR.TWO", &second.id).unwrap();
    assert_eq!(
        get(&retired_session, "/api/admin/domains")
            .await
            .unwrap()
            .status(),
        401
    );
    let rebound = create(&mut db, "operator.two").unwrap();
    assert_ne!(rebound.id, second.id);
    assert!(retire(&mut db, "operator.two", &second.id).is_err());
    let fresh_grant = URL_SAFE_NO_PAD.encode([10; 32]);
    issue(&mut db, "operator.two", &fresh_grant).unwrap();
    let mut fresh_key =
        enroll_named(&live, ORIGIN, "operator.two", &rebound.id, &fresh_grant).await;
    assert_eq!(unfinished.send().await.unwrap().status(), 401);
    assert_eq!(
        get(&retired_session, "/api/admin/domains")
            .await
            .unwrap()
            .status(),
        401
    );
    assert_eq!(
        sign_in(&live, &mut fresh_key, ORIGIN, "operator.two")
            .await
            .status(),
        204
    );
    assert_eq!(
        get(&owner_cookie, "/api/admin/domains")
            .await
            .unwrap()
            .status(),
        200
    );
    delegated_access(&live, ORIGIN, &owner_cookie).await;
}

async fn delegated_access(live: &live::Live, origin: &str, owner_cookie: &str) {
    for name in ["east.test", "west.test", "private.test"] {
        live.core.add_domain(name).await.unwrap();
    }
    let get = |path: &str, cookie: &str| {
        live.http
            .get(format!("{}{path}", live.base))
            .header("cookie", cookie)
            .send()
    };
    let post = |path: &str, cookie: &str, proof: &str, body: serde_json::Value| {
        live.http
            .post(format!("{}{path}", live.base))
            .header("cookie", cookie)
            .header("origin", origin)
            .header("x-mailrs-admin-csrf", proof)
            .json(&body)
            .send()
    };
    let directory = "/api/management/administrators";
    let owner: serde_json::Value = get("/api/management/session", owner_cookie)
        .await
        .unwrap()
        .json()
        .await
        .unwrap();
    let owner_csrf = owner["csrf_token"].as_str().unwrap();
    let request = json!({"username":"regional","domains":["West.test","east.test"]});
    for domains in [json!([]), json!(["missing.test", "west.test"])] {
        assert_eq!(
            post(
                directory,
                owner_cookie,
                owner_csrf,
                json!({"username":"regional","domains":domains})
            )
            .await
            .unwrap()
            .status(),
            422
        );
    }
    assert_eq!(
        post(directory, owner_cookie, "", request.clone())
            .await
            .unwrap()
            .status(),
        403
    );
    let granted = post(directory, owner_cookie, owner_csrf, request.clone())
        .await
        .unwrap();
    assert_eq!(granted.status(), 201);
    let data: serde_json::Value = granted.json().await.unwrap();
    let id = data["administrator"]["id"].as_str().unwrap();
    let grant = data["enrollment_grant"].as_str().unwrap();
    assert_eq!(
        post(directory, owner_cookie, owner_csrf, request.clone())
            .await
            .unwrap()
            .status(),
        409
    );
    let mut key = enroll_named(live, origin, "regional", id, grant).await;
    let logged = sign_in(live, &mut key, origin, "regional").await;
    assert_eq!(logged.status(), 204);
    let cookie = cookie(&logged, "__Host-mailrs_admin");
    let me: serde_json::Value = get("/api/management/session", &cookie)
        .await
        .unwrap()
        .json()
        .await
        .unwrap();
    let csrf = me["csrf_token"].as_str().unwrap();
    assert_eq!(
        me["scope"],
        json!({"kind":"domains","domains":["east.test","west.test"]})
    );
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
    let lists = "/api/admin/greylist/local-lists";
    let rule = json!({"kind":"domain","list":"black","value":"grey-test.invalid"});
    assert_eq!(get(lists, &cookie).await.unwrap().status(), 403);
    assert_eq!(
        post(lists, &cookie, csrf, rule.clone())
            .await
            .unwrap()
            .status(),
        403
    );
    assert_eq!(
        post(lists, owner_cookie, "", rule.clone())
            .await
            .unwrap()
            .status(),
        403
    );
    let row = post(lists, owner_cookie, owner_csrf, rule)
        .await
        .unwrap()
        .error_for_status()
        .unwrap()
        .json::<serde_json::Value>()
        .await
        .unwrap();
    assert_eq!(row["created_by"], owner["id"]);
    let entries = get(lists, owner_cookie)
        .await
        .unwrap()
        .json::<serde_json::Value>()
        .await
        .unwrap();
    assert!(entries["items"].as_array().unwrap().contains(&row));
    let remove_url = format!("{}{lists}/{}", live.base, row["id"].as_i64().unwrap());
    for (session, proof, status) in [
        (&cookie[..], csrf, 403),
        (owner_cookie, "", 403),
        (owner_cookie, owner_csrf, 204),
        (owner_cookie, owner_csrf, 404),
    ] {
        assert_eq!(
            live.http
                .delete(&remove_url)
                .header("origin", origin)
                .header("cookie", session)
                .header("x-mailrs-admin-csrf", proof)
                .send()
                .await
                .unwrap()
                .status(),
            status
        );
    }
    assert!(
        live.audit_facts("greylist.add")
            .iter()
            .any(|r| r["actor"] == owner["id"] && r["target"] == "grey-test.invalid")
    );
    let config_path = "/api/admin/system-config";
    let max_size = format!("{config_path}/max_message_size_bytes");
    assert_eq!(get(config_path, &cookie).await.unwrap().status(), 403);
    assert_eq!(get(config_path, owner_cookie).await.unwrap().status(), 200);
    for (session, proof, status) in [
        (&cookie[..], csrf, 403),
        (owner_cookie, "", 403),
        (owner_cookie, owner_csrf, 204),
    ] {
        assert_eq!(
            post(&max_size, session, proof, json!({"value":"31457280"}))
                .await
                .unwrap()
                .status(),
            status
        );
    }
    assert!(
        live.audit_facts("system_config.set")
            .iter()
            .any(|row| row["actor"] == owner["id"]
                && row["target"] == "max_message_size_bytes"
                && !row.to_string().contains("31457280"))
    );
    assert_eq!(
        live.http
            .delete(format!("{}{max_size}", live.base))
            .header("cookie", owner_cookie)
            .header("origin", origin)
            .header("x-mailrs-admin-csrf", owner_csrf)
            .send()
            .await
            .unwrap()
            .status(),
        204
    );
    let directory_path = "/api/admin/accounts";
    let scoped: serde_json::Value = get(directory_path, &cookie)
        .await
        .unwrap()
        .error_for_status()
        .unwrap()
        .json()
        .await
        .unwrap();
    let scoped = scoped["items"].as_array().unwrap();
    assert!(
        scoped
            .iter()
            .all(|row| matches!(row["domain"].as_str(), Some("west.test" | "east.test")))
    );
    let mailbox = scoped
        .iter()
        .find(|r| r["address"] == "quota@east.test")
        .unwrap();
    assert!(mailbox.get("recovery_email").is_none());
    let all: serde_json::Value = get(directory_path, owner_cookie)
        .await
        .unwrap()
        .error_for_status()
        .unwrap()
        .json()
        .await
        .unwrap();
    let all = all["items"].as_array().unwrap();
    assert!(all.iter().any(|r| r["address"] == "unlisted@private.test"));
    let mailbox = all
        .iter()
        .find(|r| r["address"] == "quota@east.test")
        .unwrap();
    assert_eq!(mailbox["recovery_email"], "private-recovery@external.test");
    let quota = "/api/admin/accounts/Quota%40East.Test/quota";
    let other_quota = "/api/admin/accounts/quota%40private.test/quota";
    let missing = "/api/admin/accounts/missing%40east.test/quota";
    let value = json!({"quota_bytes": 4096});
    for (path, proof, body, expected) in [
        (other_quota, csrf, value.clone(), 403),
        (missing, csrf, value.clone(), 404),
        (quota, "", value.clone(), 403),
        (quota, csrf, json!({"quota_bytes":-2}), 422),
        (quota, csrf, value.clone(), 204),
    ] {
        assert_eq!(
            post(path, &cookie, proof, body).await.unwrap().status(),
            expected
        );
    }
    assert_eq!(get(other_quota, &cookie).await.unwrap().status(), 403);
    for session in [&cookie[..], owner_cookie] {
        let got: serde_json::Value = get(quota, session)
            .await
            .unwrap()
            .error_for_status()
            .unwrap()
            .json()
            .await
            .unwrap();
        assert_eq!(got, value);
    }
    let rows: serde_json::Value = get("/api/admin/domains", &cookie)
        .await
        .unwrap()
        .json()
        .await
        .unwrap();
    assert_eq!(rows["can_manage_hosting"], false);
    let mut names: Vec<_> = rows["items"]
        .as_array()
        .unwrap()
        .iter()
        .map(|row| row["name"].as_str().unwrap())
        .collect();
    names.sort_unstable();
    assert_eq!(names, ["east.test", "west.test"]);
    let aliases = "/api/admin/aliases";
    for (source, target, expected) in [
        ("team@east.test", "staff@west.test", 200),
        ("team@west.test", "staff@west.test", 200),
        ("team@private.test", "staff@east.test", 403),
        ("team@east.test", "staff@private.test", 403),
    ] {
        assert_eq!(
            post(
                aliases,
                &cookie,
                csrf,
                json!({"source_address":source,"target_address":target})
            )
            .await
            .unwrap()
            .status(),
            expected
        );
    }
    assert_eq!(
        post(
            aliases,
            owner_cookie,
            owner_csrf,
            json!({"source_address":"team@private.test","target_address":"staff@east.test"})
        )
        .await
        .unwrap()
        .status(),
        200
    );
    let listed: serde_json::Value = get(aliases, &cookie).await.unwrap().json().await.unwrap();
    assert_eq!(listed["items"].as_array().unwrap().len(), 2);
    assert!(!listed.to_string().contains("private.test"));
    assert_eq!(
        live.http
            .delete(format!("{}{aliases}/team%40private.test", live.base))
            .header("origin", origin)
            .header("cookie", &cookie)
            .header("x-mailrs-admin-csrf", csrf)
            .send()
            .await
            .unwrap()
            .status(),
        403
    );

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
    let change = |cookie: &str, csrf: &str, revision: u64, domains: &[&str]| {
        live.http
            .put(format!("{}{directory}/{id}/domains", live.base))
            .header("cookie", cookie)
            .header("origin", origin)
            .header("x-mailrs-admin-csrf", csrf)
            .json(&json!({"username":"regional","revision":revision,"domains":domains}))
            .send()
    };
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
    let revision = data["administrator"]["revision"].as_u64().unwrap();
    assert_eq!(
        change(&cookie, csrf, revision, &["private.test"])
            .await
            .unwrap()
            .status(),
        403
    );
    assert_eq!(
        change(owner_cookie, owner_csrf, revision, &["missing.test"])
            .await
            .unwrap()
            .status(),
        422
    );
    let (east, west) = tokio::join!(
        change(owner_cookie, owner_csrf, revision, &["east.test"]),
        change(owner_cookie, owner_csrf, revision, &["west.test"])
    );
    let east = east.unwrap();
    let west = west.unwrap();
    let statuses = (east.status().as_u16(), west.status().as_u16());
    assert!(
        matches!(statuses, (200, 409) | (409, 200)),
        "concurrent updates: {statuses:?}"
    );
    let (saved, kept) = if statuses.0 == 200 {
        (east, "east.test")
    } else {
        (west, "west.test")
    };
    let saved: serde_json::Value = saved.json().await.unwrap();
    let live_domains: serde_json::Value = get("/api/admin/domains", &cookie)
        .await
        .unwrap()
        .json()
        .await
        .unwrap();
    assert_eq!(live_domains["items"].as_array().unwrap().len(), 1);
    assert_eq!(live_domains["items"][0]["name"], kept);
    let listed: serde_json::Value = get(aliases, &cookie).await.unwrap().json().await.unwrap();
    assert_eq!(listed["items"].as_array().unwrap().len(), 1);
    assert_eq!(listed["items"][0]["domain"], kept);

    assert_eq!(
        change(
            owner_cookie,
            owner_csrf,
            revision,
            &["east.test", "west.test"]
        )
        .await
        .unwrap()
        .status(),
        409
    );
    let empty = change(
        owner_cookie,
        owner_csrf,
        saved["revision"].as_u64().unwrap(),
        &[],
    )
    .await
    .unwrap();
    assert_eq!(empty.status(), 200);
    let me: serde_json::Value = get("/api/management/session", &cookie)
        .await
        .unwrap()
        .json()
        .await
        .unwrap();
    assert_eq!(me["scope"]["domains"], json!([]));
    let denied = format!("/api/admin/domains/{kept}/check");
    assert_eq!(
        post(&denied, &cookie, csrf, json!({}))
            .await
            .unwrap()
            .status(),
        403
    );
    assert_eq!(
        post("/api/management/sessions/revoke", &cookie, csrf, json!({}))
            .await
            .unwrap()
            .status(),
        204
    );
    assert_eq!(
        get("/api/admin/domains", &cookie).await.unwrap().status(),
        401
    );
    assert_eq!(get(directory, owner_cookie).await.unwrap().status(), 200);
}

async fn management_session(
    live: &live::Live,
    authenticator: &mut SoftPasskey,
    origin: &str,
    db: &mut kevy_client::Connection,
) {
    assert_eq!(
        sign_in(live, authenticator, origin, "another")
            .await
            .status(),
        401
    );
    let result = sign_in(live, authenticator, origin, "test.owner").await;
    assert_eq!(result.status(), 204);
    let management = cookie(&result, "__Host-mailrs_admin");
    let get = |path: &str, cookies: &str| {
        live.http
            .get(format!("{}{path}", live.base))
            .header("cookie", cookies)
            .send()
    };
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
    assert_eq!(exports[0]["target"], "admin:audit_log");
    let logout = |from: &str, csrf: &str| {
        live.http
            .post(format!("{}/api/management/logout", live.base))
            .header("cookie", &both)
            .header("origin", from)
            .header("x-mailrs-admin-csrf", csrf)
            .send()
    };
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
    let add = |source: &str, proof: &str| {
        live.http
            .post(format!("{}/api/admin/domains", live.base))
            .header("origin", source)
            .header("cookie", &both)
            .header("x-mailrs-admin-csrf", proof)
            .json(&serde_json::json!({"name":domain}))
            .send()
    };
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
