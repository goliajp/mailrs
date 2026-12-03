//! A real installation administrator session for HTTP integration tests.
use crate::live;
use base64::{Engine, engine::general_purpose::URL_SAFE_NO_PAD};
use serde_json::json;
use webauthn_authenticator_rs::{prelude::*, softpasskey::SoftPasskey};

pub(crate) async fn enroll_named(
    live: &live::Live,
    origin: &str,
    username: &str,
    id: &str,
    grant: &str,
) -> SoftPasskey {
    let registration = live
        .http
        .post(format!("{}/api/management/enrollment/start", live.base))
        .header("origin", origin)
        .json(&json!({"username":username,"grant":grant}))
        .send()
        .await
        .unwrap();
    let challenge: CreationChallengeResponse = registration
        .error_for_status()
        .unwrap()
        .json()
        .await
        .unwrap();
    assert_eq!(
        challenge.public_key.user.id.as_slice(),
        URL_SAFE_NO_PAD.decode(id).unwrap()
    );
    let mut second_key = SoftPasskey::new(true);
    let credential = second_key
        .do_registration(Url::parse(origin).unwrap(), challenge)
        .unwrap();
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
    authenticator: &mut SoftPasskey,
    origin: &str,
    username: &str,
) -> reqwest::RequestBuilder {
    assertion_with_code(live, authenticator, origin, username, None).await
}

pub(crate) async fn assertion_with_code(
    live: &live::Live,
    authenticator: &mut SoftPasskey,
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
    let assertion = authenticator
        .do_authentication(Url::parse(origin).unwrap(), response.json().await.unwrap())
        .unwrap();
    let mut assertion = serde_json::to_value(assertion).unwrap();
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
    authenticator: &mut SoftPasskey,
    origin: &str,
    username: &str,
) -> reqwest::Response {
    let finish = pending_assertion(live, authenticator, origin, username).await;
    let result = finish.try_clone().unwrap().send().await.unwrap();
    assert_eq!(finish.send().await.unwrap().status(), 401);
    result
}
