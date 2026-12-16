//! The founder's first passkey: the grant is spent once, from the admin
//! origin only.

use base64::{Engine, engine::general_purpose::URL_SAFE_NO_PAD};
use mailrs_core_sidestate::installation::enrollment::issue;
use serde_json::{Value, json};
use webauthn_l3::soft::SoftAuthenticator;

use super::http;
use crate::live::Live;
use crate::management::{register, user_id};

pub(super) async fn enroll(
    live: &Live,
    origin: &str,
    db: &mut kevy_client::Connection,
    founding_id: &str,
    grant: &str,
) -> SoftAuthenticator {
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
    let options: Value = response.json().await.unwrap();
    assert_eq!(
        user_id(&options),
        URL_SAFE_NO_PAD.decode(founding_id).unwrap()
    );
    assert_eq!(start(origin, grant).await.unwrap().status(), 403);
    let mut authenticator = SoftAuthenticator::new(origin);
    let credential = register(&mut authenticator, &options);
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
