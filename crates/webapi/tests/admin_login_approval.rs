//! The same challenged mailbox from three clients, with an existing session.
mod live;
use base64::{Engine, engine::general_purpose::STANDARD};
use serde_json::{Value, json};

const TARGET: &str = "target@example.test";
const ADMIN: &str = "operator@example.test";
const PASSWORD: &str = "test-password-only";

async fn attempt(live: &live::Live, ip: &str, password: &str, code: Option<&str>) -> (u16, Value) {
    let r = live
        .http
        .post(format!("{}/api/auth/login", live.base))
        .header("x-forwarded-for", ip)
        .json(&json!({"address":TARGET, "password":password, "admin_code":code}))
        .send()
        .await
        .unwrap();
    let status = r.status().as_u16();
    (status, r.json().await.unwrap_or(Value::Null))
}

fn approval_codes(kevy: &str) -> Vec<String> {
    let mut net = kevy_client::Connection::connect(kevy).unwrap();
    let ids = net
        .lrange(
            mailrs_core_sidestate::families::outbound::PENDING_IDX,
            0,
            -1,
        )
        .unwrap();
    let mut codes = Vec::new();
    for id in ids {
        let k = mailrs_core_sidestate::families::outbound::job_key(String::from_utf8(id).unwrap());
        let blob = net.hget(k.as_bytes(), b"blob").unwrap().unwrap();
        let row: Value = serde_json::from_slice(&blob).unwrap();
        let mail = String::from_utf8(
            STANDARD
                .decode(row["message_data_b64"].as_str().unwrap())
                .unwrap(),
        )
        .unwrap();
        if !mail.contains("Mailrs sign-in approval") {
            continue;
        }
        assert_eq!(row["recipient"], ADMIN);
        let body = mail
            .split_once("\r\n\r\n")
            .unwrap()
            .1
            .split_whitespace()
            .collect::<String>();
        let body = String::from_utf8(STANDARD.decode(body).unwrap()).unwrap();
        codes.push(
            body.split_once("code: ")
                .unwrap()
                .1
                .split_whitespace()
                .next()
                .unwrap()
                .to_owned(),
        );
    }
    codes
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn challenged_login_requires_the_code_and_password_together() {
    let (_server, kevy) = mailrs_test_docker::kevy::kevy_server().await;
    // SAFETY: the only test in this binary, before building either service.
    unsafe { std::env::set_var("MAILRS_KEVY_URL", &kevy) };
    let live = live::start(&kevy).await;
    live.add_account(TARGET, PASSWORD).await;
    live.add_account(ADMIN, "test-operator-password").await;

    let session = live.login(TARGET, PASSWORD).await;
    // Independent protocol workers share policy state. Mix a stale device,
    // distributed failures and a successful web login behind the same NAT.
    let office = "198.51.100.25";
    let spraying_source = "203.0.113.188";
    let mut workers = tokio::task::JoinSet::new();
    for n in 1..=5 {
        let guard = mailrs_auth_guard::kevy::guard_for(Some(&kevy));
        workers.spawn(async move {
            guard
                .failed(format!("192.0.2.{n}").parse().unwrap(), TARGET)
                .await;
            guard
                .failed(office.parse().unwrap(), "old-device@example.test")
                .await;
            guard
                .failed(
                    spraying_source.parse().unwrap(),
                    &format!("user{n}@example.test"),
                )
                .await;
        });
    }
    while let Some(result) = workers.join_next().await {
        result.unwrap();
    }
    let colleague = live
        .http
        .post(format!("{}/api/auth/login", live.base))
        .header("x-forwarded-for", office)
        .json(&json!({"address":ADMIN,"password":"test-operator-password"}))
        .send()
        .await
        .unwrap()
        .json::<Value>()
        .await
        .unwrap();
    assert!(
        colleague["token"].is_string(),
        "a colleague behind the shared NAT can still log in"
    );
    let guard = mailrs_auth_guard::kevy::guard_for(Some(&kevy));
    let alerts = guard.take_alerts(100).await.unwrap();
    assert_eq!(
        alerts
            .iter()
            .filter(
                |a| a.subject == TARGET && a.kind == mailrs_auth_guard::alerts::Kind::AccountLocked
            )
            .count(),
        1
    );
    assert_eq!(attempt(&live, spraying_source, PASSWORD, None).await.0, 429);
    assert_eq!(
        alerts
            .iter()
            .filter(|a| a.subject == spraying_source
                && a.kind == mailrs_auth_guard::alerts::Kind::SourceLocked)
            .count(),
        1
    );
    let ip = "198.51.100.8";
    let expected = json!({"requires_totp":true,"factor":"administrator"});
    assert_eq!(
        attempt(&live, ip, "wrong", None).await,
        (200, expected.clone())
    );
    assert!(
        approval_codes(&kevy).is_empty(),
        "wrong passwords never send approval mail"
    );
    // An installation with no approval recipient must recover as soon as its
    // administrator is configured. Only a successfully queued code uses quota.
    assert_eq!(
        attempt(&live, ip, PASSWORD, None).await,
        (200, expected.clone())
    );
    assert!(approval_codes(&kevy).is_empty());
    live.make_super(ADMIN);
    let (first, second) = tokio::join!(
        attempt(&live, ip, PASSWORD, None),
        attempt(&live, ip, PASSWORD, None)
    );
    assert_eq!(first, (200, expected.clone()));
    assert_eq!(second, (200, expected.clone()));
    let codes = approval_codes(&kevy);
    assert_eq!(codes.len(), 1, "one approval message for both requests");
    let code = &codes[0];
    assert_eq!(
        attempt(&live, "198.51.100.9", PASSWORD, Some(code)).await.0,
        401
    );
    assert_eq!(attempt(&live, ip, "wrong", Some(code)).await.0, 401);
    assert_eq!(
        live.call(reqwest::Method::GET, "/api/auth/me", &session, None)
            .await
            .0,
        200
    );
    let (_, ok) = attempt(&live, ip, PASSWORD, Some(code)).await;
    assert!(ok["token"].is_string());
    for n in 1..=5 {
        assert_eq!(
            attempt(&live, &format!("203.0.113.{n}"), "wrong", None)
                .await
                .0,
            401
        );
    }
    assert_eq!(attempt(&live, ip, PASSWORD, Some(code)).await.0, 401);
}
