//! The founder's first passkey: the grant is spent once, from the admin
//! origin only.

use base64::{Engine, engine::general_purpose::URL_SAFE_NO_PAD};
use mailrs_core_sidestate::installation::enrollment::issue;
use serde_json::json;
use webauthn_authenticator_rs::{prelude::*, softpasskey::SoftPasskey};

use super::http;
use crate::live::Live;

pub(super) async fn enroll(
    live: &Live,
    origin: &str,
    db: &mut kevy_client::Connection,
    founding_id: &str,
    grant: &str,
) -> SoftPasskey {
    let start = |origin: &str, grant: &str| http::start(live, origin, grant);
    assert_eq!(
        start("https://mail.example.test", grant)
            .await
            .unwrap()
            .status(),
        403
    );
    let response = start(origin, grant).await.unwrap();
    assert_eq!(response.status(), 200);
    let challenge: CreationChallengeResponse = response.json().await.unwrap();
    assert_eq!(
        challenge.public_key.user.id.as_slice(),
        URL_SAFE_NO_PAD.decode(founding_id).unwrap()
    );
    assert_eq!(start(origin, grant).await.unwrap().status(), 403);
    let mut authenticator = SoftPasskey::new(true);
    let credential = authenticator
        .do_registration(Url::parse(origin).unwrap(), challenge)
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
    let finished = finish(origin).await.unwrap();
    assert_eq!(finished.status(), 204);
    assert!(finished.headers().get("set-cookie").is_none());
    assert_eq!(finish(origin).await.unwrap().status(), 403);
    assert!(issue(db, "test.owner", grant).is_err());
    authenticator
}
