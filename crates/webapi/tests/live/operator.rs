use crate::{
    live,
    management::{cookie, enroll_named, sign_in},
};
use base64::{Engine, engine::general_purpose::URL_SAFE_NO_PAD};

pub(crate) const ORIGIN: &str = "https://admin.example.test";

pub(crate) struct Operator {
    #[allow(dead_code)]
    pub id: String,
    pub cookie: String,
    pub csrf: String,
}

#[allow(dead_code)]
pub(crate) async fn operator(live: &live::Live, store: &str) -> Operator {
    operator_with_key(live, store).await.0
}

pub(crate) async fn operator_with_key(
    live: &live::Live,
    store: &str,
) -> (
    Operator,
    webauthn_authenticator_rs::softpasskey::SoftPasskey,
) {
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
    (
        Operator {
            id: me["id"].as_str().unwrap().to_owned(),
            cookie,
            csrf: me["csrf_token"].as_str().unwrap().to_owned(),
        },
        key,
    )
}

impl Operator {
    #[allow(dead_code)]
    pub(crate) async fn call(
        &self,
        live: &live::Live,
        method: reqwest::Method,
        path: &str,
        body: Option<serde_json::Value>,
    ) -> (u16, serde_json::Value) {
        let mut req = self.request(live, method, path);
        if let Some(body) = body {
            req = req.json(&body);
        }
        let res = req.send().await.unwrap();
        let status = res.status().as_u16();
        (
            status,
            serde_json::from_slice(&res.bytes().await.unwrap()).unwrap_or(serde_json::Value::Null),
        )
    }

    #[allow(dead_code)]
    pub(crate) async fn mcp_tool(
        &self,
        live: &live::Live,
        name: &str,
        arguments: serde_json::Value,
    ) -> Result<serde_json::Value, serde_json::Value> {
        let reply: serde_json::Value = self.request(live, reqwest::Method::POST, "/api/management/mcp")
            .header("accept", "application/json, text/event-stream")
            .header("mcp-protocol-version", "2025-03-26")
            .json(&serde_json::json!({"jsonrpc":"2.0","id":1,"method":"tools/call","params":{"name":name,"arguments":arguments}}))
            .send().await.unwrap().error_for_status().unwrap().json().await.unwrap();
        if let Some(error) = reply.get("error") {
            return Err(error.clone());
        }
        if reply["result"]["isError"] == true {
            return Err(reply["result"].clone());
        }
        Ok(serde_json::from_str(
            reply["result"]["content"][0]["text"]
                .as_str()
                .expect("JSON tool response"),
        )
        .unwrap())
    }

    pub(crate) fn request(
        &self,
        live: &live::Live,
        method: reqwest::Method,
        path: &str,
    ) -> reqwest::RequestBuilder {
        live.http
            .request(method, format!("{}{path}", live.base))
            .header("cookie", &self.cookie)
            .header("origin", ORIGIN)
            .header("x-mailrs-admin-csrf", &self.csrf)
    }
}
