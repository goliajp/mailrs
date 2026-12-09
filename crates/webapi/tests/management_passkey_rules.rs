//! What the management passkey ceremonies refuse: a replayed or retried
//! flow, a login without user verification or with a counter that went
//! back, a deleted passkey, and a credential ID that is already enrolled.
//! A passkey stored by the previous WebAuthn library still signs in.
mod live;
#[path = "live/management.rs"]
mod management;
#[path = "live/operator.rs"]
mod operator;

use base64::{Engine, engine::general_purpose::URL_SAFE_NO_PAD as B64};
use mailrs_core_sidestate::installation::{administrators, enrollment, login};
use management::{authenticate, cookie, enroll_named, pending_assertion, register, sign_in};
use operator::{ORIGIN, Operator};
use reqwest::Method;
use serde_json::{Value, json};
use sha2::{Digest, Sha256};
use webauthn_l3::cbor::{self, Value as Cbor};
use webauthn_l3::soft::{SoftAuthenticator, SoftCredential};

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn management_passkeys_refuse_what_they_must() {
    let (_server, url) = mailrs_test_docker::kevy::kevy_server().await;
    unsafe {
        std::env::set_var("MAILRS_KEVY_URL", &url);
        std::env::set_var("MAILRS_ADMIN_ORIGIN", ORIGIN);
    }
    let live = live::start(&url).await;
    let mut db = kevy_client::Connection::connect(&url).unwrap();
    let (op, mut key) = operator::operator_with_key(&live, &url).await;
    login_flows_are_used_once(&live, &mut key).await;
    login_needs_verification_and_a_moving_counter(&live, &mut key).await;
    registration_needs_verification(&live, &op).await;
    a_deleted_passkey_cannot_finish_a_login(&live, &op).await;
    an_enrolled_credential_id_is_refused(&live, &op, &mut db, &key).await;
    a_legacy_passkey_still_signs_in(&live, &mut db).await;
}

async fn start_login(live: &live::Live, key: &mut SoftAuthenticator) -> (String, Value) {
    let response = live
        .http
        .post(format!("{}/api/management/login/start", live.base))
        .header("origin", ORIGIN)
        .json(&json!({"username":"operator"}))
        .send()
        .await
        .unwrap();
    assert_eq!(response.status(), 200);
    let flow = cookie(&response, "__Host-mailrs_admin_flow");
    let assertion = authenticate(key, &response.json().await.unwrap()).unwrap();
    (flow, assertion)
}

async fn finish_login(live: &live::Live, flow: &str, assertion: &Value) -> u16 {
    live.http
        .post(format!("{}/api/management/login/finish", live.base))
        .header("origin", ORIGIN)
        .header("cookie", flow)
        .json(assertion)
        .send()
        .await
        .unwrap()
        .status()
        .as_u16()
}

async fn login_flows_are_used_once(live: &live::Live, key: &mut SoftAuthenticator) {
    // sign_in sends the same finish twice and expects 401 the second time
    assert_eq!(sign_in(live, key, ORIGIN, "operator").await.status(), 204);
    let (flow, assertion) = start_login(live, key).await;
    let mut tampered = assertion.clone();
    let mut signature = B64
        .decode(assertion["response"]["signature"].as_str().unwrap())
        .unwrap();
    let last = signature.len() - 1;
    signature[last] ^= 1;
    tampered["response"]["signature"] = B64.encode(signature).into();
    assert_eq!(finish_login(live, &flow, &tampered).await, 401);
    // the refused attempt spent the flow
    assert_eq!(finish_login(live, &flow, &assertion).await, 401);
}

async fn login_needs_verification_and_a_moving_counter(
    live: &live::Live,
    key: &mut SoftAuthenticator,
) {
    key.user_verified = false;
    let (flow, assertion) = start_login(live, key).await;
    assert_eq!(finish_login(live, &flow, &assertion).await, 401);
    key.user_verified = true;
    assert_eq!(sign_in(live, key, ORIGIN, "operator").await.status(), 204);
    let stored = key.credentials[0].sign_count;
    key.credentials[0].sign_count = stored - 2;
    let (flow, assertion) = start_login(live, key).await;
    assert_eq!(finish_login(live, &flow, &assertion).await, 401);
    key.credentials[0].sign_count = stored + 10;
    assert_eq!(sign_in(live, key, ORIGIN, "operator").await.status(), 204);
}

async fn add_passkey(live: &live::Live, op: &Operator, label: &str) -> Value {
    let (status, start) = op
        .call(
            live,
            Method::POST,
            "/api/management/passkeys/start",
            Some(json!({"label":label})),
        )
        .await;
    assert_eq!(status, 200, "{start}");
    start
}

async fn finish_passkey(live: &live::Live, op: &Operator, flow: &Value, credential: Value) -> u16 {
    op.call(
        live,
        Method::POST,
        "/api/management/passkeys/finish",
        Some(json!({"flow":flow,"credential":credential})),
    )
    .await
    .0
}

async fn registration_needs_verification(live: &live::Live, op: &Operator) {
    let start = add_passkey(live, op, "Unverified").await;
    let mut unverified = SoftAuthenticator::new(ORIGIN);
    unverified.user_verified = false;
    let credential = register(&mut unverified, &start["options"]);
    assert_eq!(
        finish_passkey(live, op, &start["flow"], credential).await,
        401
    );
    let verified = register(&mut SoftAuthenticator::new(ORIGIN), &start["options"]);
    assert_eq!(
        finish_passkey(live, op, &start["flow"], verified).await,
        401
    );
}

async fn a_deleted_passkey_cannot_finish_a_login(live: &live::Live, op: &Operator) {
    let start = add_passkey(live, op, "Second").await;
    let mut second = SoftAuthenticator::new(ORIGIN);
    let credential = register(&mut second, &start["options"]);
    assert_eq!(
        finish_passkey(live, op, &start["flow"], credential).await,
        201
    );
    let pending = pending_assertion(live, &mut second, ORIGIN, "operator").await;
    let (status, list) = op
        .call(live, Method::GET, "/api/management/passkeys", None)
        .await;
    assert_eq!(status, 200);
    let items = list["items"].as_array().unwrap();
    let row = items.iter().find(|k| k["label"] == "Second").unwrap();
    let path = format!("/api/management/passkeys/{}", row["id"].as_str().unwrap());
    assert_eq!(op.call(live, Method::DELETE, &path, None).await.0, 204);
    assert_eq!(pending.send().await.unwrap().status(), 401);
}

// a registration response for `id` instead of the authenticator's own ID;
// `none` attestation signs nothing, so only the authenticator data changes
fn with_credential_id(response: &Value, id: &[u8]) -> Value {
    let object = B64
        .decode(response["response"]["attestationObject"].as_str().unwrap())
        .unwrap();
    let decoded = cbor::decode(&object).unwrap();
    let auth = decoded.get_text("authData").unwrap().as_bytes().unwrap();
    // rpIdHash 32, flags 1, counter 4, AAGUID 16, ID length 2, ID, key
    let old = usize::from(u16::from_be_bytes([auth[53], auth[54]]));
    let mut forged = auth[..53].to_vec();
    forged.extend_from_slice(&u16::try_from(id.len()).unwrap().to_be_bytes());
    forged.extend_from_slice(id);
    forged.extend_from_slice(&auth[55 + old..]);
    let object = cbor::encode(&Cbor::Map(vec![
        (Cbor::Text("fmt"), Cbor::Text("none")),
        (Cbor::Text("attStmt"), Cbor::Map(vec![])),
        (Cbor::Text("authData"), Cbor::Bytes(&forged)),
    ]));
    let mut response = response.clone();
    response["id"] = B64.encode(id).into();
    response["rawId"] = B64.encode(id).into();
    response["response"]["attestationObject"] = B64.encode(object).into();
    response
}

async fn an_enrolled_credential_id_is_refused(
    live: &live::Live,
    op: &Operator,
    db: &mut kevy_client::Connection,
    own: &SoftAuthenticator,
) {
    let grant = B64.encode([51; 32]);
    let second = administrators::create(db, "second").unwrap();
    enrollment::issue(db, "second", &grant).unwrap();
    let other = enroll_named(live, ORIGIN, "second", &second.id, &grant).await;
    let taken = [&other.credentials[0].id, &own.credentials[0].id];
    for id in taken {
        let start = add_passkey(live, op, "Copy").await;
        let response = register(&mut SoftAuthenticator::new(ORIGIN), &start["options"]);
        let forged = with_credential_id(&response, id);
        assert_eq!(finish_passkey(live, op, &start["flow"], forged).await, 401);
    }

    let third = administrators::create(db, "third").unwrap();
    let enroll = |grant: &str| {
        live.http
            .post(format!("{}/api/management/enrollment/start", live.base))
            .header("origin", ORIGIN)
            .json(&json!({"username":"third","grant":grant}))
            .send()
    };
    let finish = |credential: Value| {
        live.http
            .post(format!("{}/api/management/enrollment/finish", live.base))
            .header("origin", ORIGIN)
            .json(&json!({"username":"third","credential":credential}))
            .send()
    };
    let grant = B64.encode([52; 32]);
    enrollment::issue(db, "third", &grant).unwrap();
    let options: Value = enroll(&grant).await.unwrap().json().await.unwrap();
    let response = register(&mut SoftAuthenticator::new(ORIGIN), &options);
    let forged = with_credential_id(&response, &other.credentials[0].id);
    assert_eq!(finish(forged).await.unwrap().status(), 403);
    // the refused attempt spent the ceremony; a new host grant starts another
    assert_eq!(finish(response).await.unwrap().status(), 403);
    let grant = B64.encode([53; 32]);
    enrollment::issue(db, "third", &grant).unwrap();
    let options: Value = enroll(&grant).await.unwrap().json().await.unwrap();
    assert_eq!(
        management::user_id(&options),
        B64.decode(&third.id).unwrap()
    );
    let response = register(&mut SoftAuthenticator::new(ORIGIN), &options);
    assert_eq!(finish(response).await.unwrap().status(), 204);
}

async fn a_legacy_passkey_still_signs_in(live: &live::Live, db: &mut kevy_client::Connection) {
    let fixture: Value = include_str!("fixtures/legacy_passkeys.jsonl")
        .lines()
        .map(|l| serde_json::from_str::<Value>(l).unwrap())
        .find(|f| f["name"] == "es256_platform")
        .unwrap();
    let legacy = &fixture["legacy"]["cred"];
    let (admin, raw) = login::registered(db, "operator").unwrap();
    let mut document: Value = serde_json::from_slice(&raw).unwrap();
    let object = document.as_object_mut().unwrap();
    object.remove("passkeys");
    object.insert("credential".into(), fixture["legacy"].clone());
    object.insert("enrolled_at".into(), 1.into());
    login::update_factor(
        db,
        &admin,
        &Sha256::digest(&raw),
        &serde_json::to_vec(&document).unwrap(),
    )
    .unwrap();

    let mut key = SoftAuthenticator::new(ORIGIN);
    key.credentials.push(SoftCredential {
        id: B64.decode(legacy["cred_id"].as_str().unwrap()).unwrap(),
        rp_id: fixture["rp_id"].as_str().unwrap().into(),
        user_id: vec![0x11; 16],
        pkcs8: B64.decode(fixture["pkcs8"].as_str().unwrap()).unwrap(),
        sign_count: u32::try_from(legacy["counter"].as_u64().unwrap()).unwrap(),
    });
    assert_eq!(
        sign_in(live, &mut key, ORIGIN, "operator").await.status(),
        204
    );
    let (_, raw) = login::registered(db, "operator").unwrap();
    let stored: Value = serde_json::from_slice(&raw).unwrap();
    assert_eq!(stored["credential"]["v"], 1);
    assert_eq!(stored["credential"]["signCount"], 3);
    assert_eq!(stored["credential"]["id"], legacy["cred_id"]);
    assert_eq!(
        sign_in(live, &mut key, ORIGIN, "operator").await.status(),
        204
    );
}
