//! Installation settings stay with the owner; quotas, domains and aliases
//! are visible and writable only inside the scope.

use serde_json::{Value, json};

use super::delegation::Delegate;
use super::http;

pub(super) async fn check(d: &Delegate<'_>) {
    let (live, origin, owner_cookie) = (d.live, d.origin, d.owner_cookie);
    let (owner, owner_csrf) = (&d.owner, d.owner_csrf.as_str());
    let (cookie, csrf) = (d.cookie.clone(), d.csrf.as_str());
    let get = |path: &str, cookie: &str| http::get(live, path, cookie);
    let post = |path: &str, cookie: &str, proof: &str, body: Value| {
        http::post(live, origin, path, cookie, proof, body)
    };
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
}
