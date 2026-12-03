use crate::{
    live::Live,
    management::{cookie, sign_in},
};
use reqwest::Method;
use serde_json::{Value, json};
use webauthn_authenticator_rs::{prelude::*, softpasskey::SoftPasskey};

pub(super) async fn check(live: &Live, origin: &str, owner: &str) {
    let root = format!("{}/api/management/passkeys", live.base);
    let session_url = format!("{}/api/management/session", live.base);
    let session = live
        .http
        .get(&session_url)
        .header("cookie", owner)
        .send()
        .await
        .unwrap()
        .json::<Value>()
        .await
        .unwrap();
    let csrf = session["csrf_token"].as_str().unwrap();
    let call = |method, suffix: &str| {
        live.http
            .request(method, format!("{root}{suffix}"))
            .header("cookie", owner)
            .header("origin", origin)
            .header("x-mailrs-admin-csrf", csrf)
    };
    let original = call(Method::GET, "")
        .send()
        .await
        .unwrap()
        .json::<Value>()
        .await
        .unwrap();
    let original_id = original["items"][0]["id"].as_str().unwrap();
    assert_eq!(
        call(Method::DELETE, &format!("/{original_id}"))
            .send()
            .await
            .unwrap()
            .status(),
        409
    );
    assert_eq!(
        live.http
            .post(format!("{root}/start"))
            .header("cookie", owner)
            .header("origin", origin)
            .json(&json!({"label":"Backup"}))
            .send()
            .await
            .unwrap()
            .status(),
        403
    );
    let response = call(Method::POST, "/start")
        .json(&json!({"label":"Backup"}))
        .send()
        .await
        .unwrap();
    assert!(response.status().is_success());
    let start = response.json::<Value>().await.unwrap();
    let options: CreationChallengeResponse =
        serde_json::from_value(start["options"].clone()).unwrap();
    assert_eq!(
        options
            .public_key
            .exclude_credentials
            .as_ref()
            .unwrap()
            .len(),
        1
    );
    let mut backup = SoftPasskey::new(true);
    let credential = backup
        .do_registration(Url::parse(origin).unwrap(), options)
        .unwrap();
    let finish = json!({"flow":start["flow"],"credential":credential});
    assert_eq!(
        call(Method::POST, "/finish")
            .json(&finish)
            .send()
            .await
            .unwrap()
            .status(),
        201
    );
    assert_eq!(
        call(Method::POST, "/finish")
            .json(&finish)
            .send()
            .await
            .unwrap()
            .status(),
        401
    );
    let second_login = sign_in(live, &mut backup, origin, "test.owner").await;
    assert_eq!(second_login.status(), 204);
    let second_cookie = cookie(&second_login, "__Host-mailrs_admin");
    let second_list = live
        .http
        .get(&root)
        .header("cookie", &second_cookie)
        .send()
        .await
        .unwrap()
        .json::<Value>()
        .await
        .unwrap();
    let rows = second_list["items"].as_array().unwrap();
    assert_eq!(rows.len(), 2);
    let row = rows.iter().find(|k| k["label"] == "Backup").unwrap();
    assert_eq!(row["current"], true);
    let id = row["id"].as_str().unwrap();
    let start = call(Method::POST, "/start")
        .json(&json!({"label":"Spare"}))
        .send()
        .await
        .unwrap()
        .json::<Value>()
        .await
        .unwrap();
    let options = serde_json::from_value(start["options"].clone()).unwrap();
    let other = SoftPasskey::new(true)
        .do_registration(Url::parse(origin).unwrap(), options)
        .unwrap();
    let pending = json!({"flow":start["flow"],"credential":other});
    let second_session = live
        .http
        .get(&session_url)
        .header("cookie", &second_cookie)
        .send()
        .await
        .unwrap()
        .json::<Value>()
        .await
        .unwrap();
    let other_finish = live
        .http
        .post(format!("{root}/finish"))
        .header("cookie", &second_cookie)
        .header("origin", origin)
        .header(
            "x-mailrs-admin-csrf",
            second_session["csrf_token"].as_str().unwrap(),
        )
        .json(&pending)
        .send()
        .await
        .unwrap();
    assert_eq!(other_finish.status(), 401);

    use mailrs_core_sidestate::keys::admin::AUDIT_LOG_COUNTER;
    let mut db =
        kevy_client::Connection::connect(&std::env::var("MAILRS_KEVY_URL").unwrap()).unwrap();
    let counter = db.get(AUDIT_LOG_COUNTER).unwrap().unwrap();
    db.set(AUDIT_LOG_COUNTER, b"invalid counter").unwrap();
    assert_eq!(
        call(Method::DELETE, &format!("/{id}"))
            .send()
            .await
            .unwrap()
            .status(),
        503
    );
    db.set(AUDIT_LOG_COUNTER, &counter).unwrap();
    assert_eq!(
        live.http
            .get(&session_url)
            .header("cookie", &second_cookie)
            .send()
            .await
            .unwrap()
            .status(),
        200
    );
    assert_eq!(
        call(Method::DELETE, &format!("/{id}"))
            .send()
            .await
            .unwrap()
            .status(),
        204
    );
    assert_eq!(
        call(Method::POST, "/finish")
            .json(&pending)
            .send()
            .await
            .unwrap()
            .status(),
        401
    );
    assert_eq!(
        live.http
            .get(&session_url)
            .header("cookie", second_cookie)
            .send()
            .await
            .unwrap()
            .status(),
        401
    );
    assert_eq!(
        live.http
            .get(&session_url)
            .header("cookie", owner)
            .send()
            .await
            .unwrap()
            .status(),
        200
    );
}
