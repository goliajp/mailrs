//! The offline host-issued proof works once, only with the designated account's password.
mod live;
use serde_json::{Value, json};
use sha2::{Digest, Sha256};

const ACCOUNT: &str = "root@example.test";
const PASSWORD: &str = "correct-root-password";
const CODE: &str = "MR-0123456789abcdef0123456789abcdef";
const STORE: &str = "mem://root-recovery-kit";

async fn attempt(live: &live::Live, address: &str, password: &str, code: &str) -> (u16, Value) {
    let response = live
        .http
        .post(format!("{}/api/auth/login", live.base))
        .json(&json!({"address":address,"password":password,"totp_code":code}))
        .send()
        .await
        .unwrap();
    (
        response.status().as_u16(),
        response.json().await.unwrap_or(Value::Null),
    )
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn only_the_root_can_redeem_its_kit_once_with_its_password() {
    // SAFETY: isolated integration binary, before any service starts.
    unsafe { std::env::set_var("MAILRS_KEVY_URL", STORE) };
    let live = live::start(STORE).await;
    live.add_account(ACCOUNT, PASSWORD).await;
    live.add_account("peer@example.test", PASSWORD).await;
    live.make_super(ACCOUNT);
    live.make_super("peer@example.test");
    let root = live.core.get_account_with_hash(ACCOUNT).await.unwrap();
    let id = format!("{ACCOUNT}:{}", root.public.created_at);
    let field = format!(
        "proof:{id}:{}",
        hex::encode(Sha256::digest(CODE.as_bytes()))
    );
    let mut c = kevy_client::Connection::connect(STORE).unwrap();
    c.hset(
        b"mailrs:root-recovery:v1",
        &[
            (b"principal", id.as_bytes()),
            (b"generation", b"test-kit"),
            (field.as_bytes(), b"1"),
        ],
    )
    .unwrap();

    assert_eq!(
        attempt(&live, "peer@example.test", PASSWORD, CODE).await.0,
        401
    );
    assert_eq!(attempt(&live, ACCOUNT, "wrong", CODE).await.0, 401);
    let (status, prompt) = attempt(&live, ACCOUNT, PASSWORD, "").await;
    assert!(!prompt["token"].is_string());
    assert!(status == 200 || status == 401);
    let (one, two) = tokio::join!(
        attempt(&live, ACCOUNT, PASSWORD, CODE),
        attempt(&live, ACCOUNT, PASSWORD, CODE)
    );
    let mut statuses = [one.0, two.0];
    statuses.sort();
    assert_eq!(statuses, [200, 401]);
    let success = if one.0 == 200 { one.1 } else { two.1 };
    let token = success["token"].as_str().unwrap();
    let (status, info) = live
        .call(reqwest::Method::GET, "/api/auth/totp/status", token, None)
        .await;
    assert_eq!(status, 200);
    assert_eq!(info["root_recovery"]["remaining"], 0);
    assert!(!info.to_string().contains(CODE));
}
