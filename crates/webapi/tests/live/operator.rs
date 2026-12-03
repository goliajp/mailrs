use crate::{
    live,
    management::{cookie, enroll_named, sign_in},
};
use base64::{Engine, engine::general_purpose::URL_SAFE_NO_PAD};
use serde_json::json;

pub(crate) const ORIGIN: &str = "https://admin.example.test";

pub(crate) struct Operator {
    pub cookie: String,
    pub csrf: String,
}

pub(crate) async fn operator(live: &live::Live, store: &str) -> Operator {
    use mailrs_core_sidestate::installation::{enrollment::issue, initialize};
    let mut db = kevy_client::Connection::connect(store).unwrap();
    let installation = initialize(&mut db, "operator").unwrap();
    let grant = URL_SAFE_NO_PAD.encode([42; 32]);
    issue(&mut db, "operator", &grant).unwrap();
    let mut key = enroll_named(
        live,
        ORIGIN,
        "operator",
        &installation.founding_admin_id,
        &grant,
    )
    .await;
    let response = sign_in(live, &mut key, ORIGIN, "operator").await;
    let cookie = cookie(&response, "__Host-mailrs_admin");
    let me = live
        .http
        .get(format!("{}/api/management/session", live.base))
        .header("cookie", &cookie)
        .send()
        .await
        .unwrap()
        .error_for_status()
        .unwrap()
        .json::<serde_json::Value>()
        .await
        .unwrap();
    Operator {
        cookie,
        csrf: me["csrf_token"].as_str().unwrap().to_owned(),
    }
}

impl Operator {
    pub(crate) fn set_policy(
        &self,
        live: &live::Live,
        path: &str,
        policy: &str,
    ) -> reqwest::RequestBuilder {
        live.http
            .put(format!("{}{path}", live.base))
            .header("cookie", &self.cookie)
            .header("origin", ORIGIN)
            .header("x-mailrs-admin-csrf", &self.csrf)
            .json(&json!({"policy":policy}))
    }
}
