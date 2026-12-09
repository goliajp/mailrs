//! An administrator scoped to some domains: what the scope allows, what
//! it refuses, and changing the scope while it is in use.

use serde_json::{Value, json};

use super::{delegated_accounts, delegated_denials, delegated_settings, http};
use crate::live::Live;
use crate::management::{cookie, enroll_named, sign_in};

pub(super) const DIRECTORY: &str = "/api/management/administrators";

/// The owner and the scoped administrator, as every phase uses them.
pub(super) struct Delegate<'a> {
    pub(super) live: &'a Live,
    pub(super) origin: &'a str,
    pub(super) owner_cookie: &'a str,
    pub(super) owner: Value,
    pub(super) owner_csrf: String,
    pub(super) cookie: String,
    pub(super) csrf: String,
    pub(super) id: String,
    pub(super) request: Value,
}

pub(super) async fn check(live: &Live, origin: &str, owner_cookie: &str) {
    for name in ["east.test", "west.test", "private.test"] {
        live.core.add_domain(name).await.unwrap();
    }
    let get = |path: &str, cookie: &str| http::get(live, path, cookie);
    let post = |path: &str, cookie: &str, proof: &str, body: Value| {
        http::post(live, origin, path, cookie, proof, body)
    };
    let directory = DIRECTORY;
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
    let d = Delegate {
        live,
        origin,
        owner_cookie,
        owner: owner.clone(),
        owner_csrf: owner_csrf.to_string(),
        cookie: cookie.clone(),
        csrf: csrf.to_string(),
        id: id.to_string(),
        request: request.clone(),
    };
    delegated_accounts::check(&d).await;
    delegated_settings::check(&d).await;
    delegated_denials::check(&d).await;
    let change = |cookie: &str, csrf: &str, revision: u64, domains: &[&str]| {
        live.http
            .put(format!("{}{directory}/{id}/domains", live.base))
            .header("cookie", cookie)
            .header("origin", origin)
            .header("x-mailrs-admin-csrf", csrf)
            .json(&json!({"username":"regional","revision":revision,"domains":domains}))
            .send()
    };
    let aliases = "/api/admin/aliases";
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
