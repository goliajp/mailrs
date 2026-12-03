//! Clearing a password: an instance administrator, with a recent passkey sign-in,
//! first sees what clearing would cut off, then clears. The account's
//! sessions end, its signed-in protocol connections are told to close, and
//! its password no longer signs in; its agent keys keep
//! working; the core records who cleared it; the audit log has a row. An
//! administrator who is not super is refused, and so is an address list
//! longer than the limit.

mod live;
#[path = "live/management.rs"]
mod management;
#[path = "live/operator.rs"]
mod operator;

use reqwest::Method;
use serde_json::json;

const ROOT: &str = "root@example.test";
const ADMIN: &str = "admin@example.test";
const ALICE: &str = "alice@example.test";
const PW: &str = "pw";

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn clearing_ends_sessions_and_password_sign_in() {
    // SAFETY: the only test in this binary, before anything reads kevy
    let (_server, url) = mailrs_test_docker::kevy::kevy_server().await;
    unsafe {
        std::env::set_var("MAILRS_KEVY_URL", &url);
        std::env::set_var("MAILRS_ADMIN_ORIGIN", operator::ORIGIN);
    }
    let live = live::start(&url).await;
    let op = operator::operator(&live, &url).await;
    let (_, me) = op
        .call(&live, Method::GET, "/api/management/session", None)
        .await;
    let actor = me["id"].as_str().unwrap();
    for who in [ROOT, ADMIN, ALICE] {
        live.add_account(who, PW).await;
    }
    live.make_super(ROOT);
    live.grant(ADMIN, "admin.accounts").await;

    let alice = live.login(ALICE, PW).await;
    live.confirm(&alice, PW).await;
    let (status, key) = live
        .call(
            Method::POST,
            "/api/agent/keys",
            &alice,
            Some(json!({ "name": "printer", "scopes": ["mail:read"] })),
        )
        .await;
    assert_eq!(status, 200, "agent key: {key}");
    let key = key["secret"].as_str().expect("secret").to_string();
    let (status, _) = live
        .call(Method::GET, "/api/conversations", &key, None)
        .await;
    assert_eq!(status, 200, "the agent key works before clearing");

    let body = json!({ "addresses": [ALICE, "nobody@example.test"] });
    let admin = live.login(ADMIN, PW).await;
    live.confirm(&admin, PW).await;
    let root = live.login(ROOT, PW).await;
    live.confirm(&root, PW).await;
    for path in [
        "/api/admin/password-clear/preview",
        "/api/admin/password-clear",
    ] {
        for mailbox in [&root, &admin] {
            assert_eq!(
                live.call(Method::POST, path, mailbox, Some(body.clone()))
                    .await
                    .0,
                401
            );
        }
        let refused = live
            .http
            .post(format!("{}{path}", live.base))
            .header("cookie", &op.cookie)
            .header("origin", operator::ORIGIN)
            .json(&body)
            .send()
            .await
            .unwrap();
        assert_eq!(refused.status(), 403);
    }
    let many: Vec<String> = (0..=100).map(|i| format!("u{i}@example.test")).collect();
    let (status, _) = op
        .call(
            &live,
            Method::POST,
            "/api/admin/password-clear",
            Some(json!({ "addresses": many })),
        )
        .await;
    assert_eq!(status, 413, "more than a hundred addresses");

    let (status, preview) = op
        .call(
            &live,
            Method::POST,
            "/api/admin/password-clear/preview",
            Some(body.clone()),
        )
        .await;
    assert_eq!(status, 200, "preview: {preview}");
    let rows = preview["items"].as_array().expect("items");
    let row = |a: &str| {
        rows.iter()
            .find(|r| r["address"] == a)
            .expect("row")
            .clone()
    };
    let a = row(ALICE);
    assert_eq!(a["exists"], true);
    assert!(a["cleared_at"].is_null());
    assert!(a["sessions"].as_u64().unwrap_or(0) >= 1, "{a}");
    assert_eq!(a["agent_keys"][0]["name"], "printer", "{a}");
    assert_eq!(a["agent_keys"][0]["prefix"], key[..8], "{a}");
    assert_eq!(a["totp"], false);
    assert_eq!(row("nobody@example.test")["exists"], false);
    assert_eq!(preview["issuers_configured"], false);

    // The host must be able to attribute the request before the core removes a password.
    let mut db = kevy_client::Connection::connect(&url).unwrap();
    let counter_key = mailrs_core_sidestate::keys::admin::AUDIT_LOG_COUNTER;
    let counter = db.get(counter_key).unwrap().unwrap();
    db.set(counter_key, b"invalid counter").unwrap();
    assert_eq!(
        op.call(
            &live,
            Method::POST,
            "/api/admin/password-clear",
            Some(body.clone())
        )
        .await
        .0,
        503
    );
    db.set(counter_key, &counter).unwrap();
    assert!(
        live.core
            .get_account_with_hash(ALICE)
            .await
            .unwrap()
            .public
            .password_cleared_at
            .is_none()
    );
    assert_eq!(
        live.call(Method::GET, "/api/auth/me", &alice, None).await.0,
        200
    );

    // what the protocol listeners hear: each process closes the account's
    // signed-in IMAP, POP3, ManageSieve and SMTP connections on it
    let heard = {
        use mailrs_core_sidestate::keys::signout::CHANNEL;
        let mut sub =
            kevy_client::Subscriber::connect_channels(&url, &[CHANNEL]).expect("subscribe");
        let (tx, rx) = std::sync::mpsc::channel();
        std::thread::spawn(move || {
            if let Ok((_, m)) = sub.recv_message() {
                let _ = tx.send(m);
            }
        });
        rx
    };
    let (status, done) = op
        .call(&live, Method::POST, "/api/admin/password-clear", Some(body))
        .await;
    assert_eq!(status, 200, "clear: {done}");
    let items = done["items"].as_array().expect("items");
    let result = |a: &str| {
        items
            .iter()
            .find(|r| r["address"] == a)
            .expect("item")
            .clone()
    };
    assert_eq!(result(ALICE)["result"], "cleared");
    assert!(result(ALICE)["sessions_revoked"].as_u64().unwrap_or(0) >= 1);
    assert_eq!(result("nobody@example.test")["result"], "unknown");
    let heard = heard
        .recv_timeout(std::time::Duration::from_secs(5))
        .expect("no sign-out was published");
    assert_eq!(heard, ALICE.as_bytes(), "the sign-out names the account");

    let (status, _) = live.call(Method::GET, "/api/auth/me", &alice, None).await;
    assert_eq!(status, 401, "alice's session outlived the clearing");
    let res = live
        .http
        .post(format!("{}/api/auth/login", live.base))
        .json(&json!({ "address": ALICE, "password": PW }))
        .send()
        .await
        .expect("login");
    assert_eq!(res.status(), 401, "the old password still signs in");
    let (status, _) = live
        .call(Method::GET, "/api/conversations", &key, None)
        .await;
    assert_eq!(status, 200, "an agent key stops with a password clearing");

    let acct = live
        .core
        .get_account_with_hash(ALICE)
        .await
        .expect("account");
    assert_eq!(acct.password_hash.as_deref(), Some(""));
    assert_eq!(acct.public.password_cleared_by.as_deref(), Some(actor));
    assert!(acct.public.password_cleared_at.is_some());

    let log = live.audit_facts("account.password_clear");
    let logged = &log;
    assert!(
        logged
            .iter()
            .any(|r| r["actor"] == actor && r["target"] == ALICE),
        "no audit row: {log:?}"
    );
}
