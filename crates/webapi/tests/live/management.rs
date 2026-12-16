//! A real installation administrator session for HTTP integration tests.
use crate::live;
use base64::{Engine, engine::general_purpose::URL_SAFE_NO_PAD};
use serde_json::{Value, json};
use webauthn_l3::soft::SoftAuthenticator;

/// The browser's answer to the creation options the server sent.
pub(crate) fn register(authenticator: &mut SoftAuthenticator, options: &Value) -> Value {
    let response = authenticator
        .register(&options["publicKey"].to_string())
        .unwrap();
    serde_json::from_str(&response).unwrap()
}

/// The browser's answer to the request options the server sent.
pub(crate) fn authenticate(
    authenticator: &mut SoftAuthenticator,
    options: &Value,
) -> Result<Value, webauthn_l3::Error> {
    let response = authenticator.authenticate(&options["publicKey"].to_string())?;
    Ok(serde_json::from_str(&response).unwrap())
}

/// The user handle the server asked the authenticator to store.
pub(crate) fn user_id(options: &Value) -> Vec<u8> {
    URL_SAFE_NO_PAD
        .decode(options["publicKey"]["user"]["id"].as_str().unwrap())
        .unwrap()
}

pub(crate) async fn enroll_named(
    live: &live::Live,
    origin: &str,
    username: &str,
    id: &str,
    grant: &str,
) -> SoftAuthenticator {
    let registration = live
        .http
        .post(format!("{}/api/management/enrollment/start", live.base))
        .header("origin", origin)
        .json(&json!({"username":username,"grant":grant}))
        .send()
        .await
        .unwrap();
    let options: Value = registration
        .error_for_status()
        .unwrap()
        .json()
        .await
        .unwrap();
    assert_eq!(user_id(&options), URL_SAFE_NO_PAD.decode(id).unwrap());
    let mut second_key = SoftAuthenticator::new(origin);
    let credential = register(&mut second_key, &options);
    let registered = live
        .http
        .post(format!("{}/api/management/enrollment/finish", live.base))
        .header("origin", origin)
        .json(&json!({"username":username,"credential":credential}))
        .send()
        .await
        .unwrap();
    assert_eq!(registered.status(), 204);
    second_key
}

pub(crate) fn cookie(response: &reqwest::Response, name: &str) -> String {
    let prefix = format!("{name}=");
    let value = response
        .headers()
        .get_all("set-cookie")
        .iter()
        .filter_map(|h| h.to_str().ok())
        .find(|value| value.starts_with(&prefix))
        .expect("expected cookie");
    assert!(
        value.contains("HttpOnly") && value.contains("Secure") && value.contains("SameSite=Strict")
    );
    value.split(';').next().unwrap().to_owned()
}

pub(crate) async fn pending_assertion(
    live: &live::Live,
    authenticator: &mut SoftAuthenticator,
    origin: &str,
    username: &str,
) -> reqwest::RequestBuilder {
    assertion_with_code(live, authenticator, origin, username, None).await
}

pub(crate) async fn assertion_with_code(
    live: &live::Live,
    authenticator: &mut SoftAuthenticator,
    origin: &str,
    username: &str,
    code: Option<&str>,
) -> reqwest::RequestBuilder {
    let response = live
        .http
        .post(format!("{}/api/management/login/start", live.base))
        .header("origin", origin)
        .json(&json!({"username":username}))
        .send()
        .await
        .unwrap();
    assert_eq!(response.status(), 200);
    let flow = cookie(&response, "__Host-mailrs_admin_flow");
    let mut assertion = authenticate(authenticator, &response.json().await.unwrap()).unwrap();
    if let Some(code) = code {
        assertion["verification_code"] = code.into();
    }
    live.http
        .post(format!("{}/api/management/login/finish", live.base))
        .header("origin", origin)
        .header("cookie", &flow)
        .json(&assertion)
}

pub(crate) async fn sign_in(
    live: &live::Live,
    authenticator: &mut SoftAuthenticator,
    origin: &str,
    username: &str,
) -> reqwest::Response {
    let finish = pending_assertion(live, authenticator, origin, username).await;
    let result = finish.try_clone().unwrap().send().await.unwrap();
    assert_eq!(finish.send().await.unwrap().status(), 401);
    result
}
