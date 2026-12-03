//! An administrator resetting a password over MCP signs the account out,
//! the same as over REST: no session of it is left. Its agent keys stay.

mod live;
#[path = "live/management.rs"]
mod management;
#[path = "live/operator.rs"]
mod operator;

use reqwest::Method;
use serde_json::json;

const ADMIN: &str = "admin@example.test";
const BOB: &str = "bob@example.test";

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_reset_over_mcp_leaves_no_session() {
    let (_store, url) = mailrs_test_docker::kevy::kevy_server().await;
    // SAFETY: the only test in this binary, before anything reads kevy
    unsafe {
        std::env::set_var("MAILRS_KEVY_URL", &url);
        std::env::set_var("MAILRS_ADMIN_ORIGIN", operator::ORIGIN);
    }
    let live = live::start(&url).await;
    for who in [ADMIN, BOB] {
        live.add_account(who, "pw").await;
    }
    live.grant(ADMIN, "admin.accounts").await;
    let admin = live.login(ADMIN, "pw").await;
    live.confirm(&admin, "pw").await;
    let bob = live.login(BOB, "pw").await;
    live.confirm(&bob, "pw").await;
    let (_, created) = live
        .call(
            Method::POST,
            "/api/agent/keys",
            &bob,
            Some(json!({ "name": "ci", "scopes": ["mail:read"] })),
        )
        .await;
    let key = created["secret"].as_str().expect("secret").to_string();
    let mut kevy = kevy_client::Connection::connect(&url).unwrap();
    let sessions = |kevy: &mut kevy_client::Connection| {
        kevy.scard(mailrs_core_sidestate::keys::session::by_addr_key(BOB).as_bytes())
            .unwrap()
    };
    assert_eq!(sessions(&mut kevy), 1);

    let mut mcp = live.mcp(&admin).await;
    let params = json!({"address":BOB,"password":"a much longer new passphrase"});
    assert!(mcp.tool("set_account_password", params).await.is_err());
    assert!(
        mcp.tool("list_account_agent_keys", json!({"address":BOB}))
            .await
            .is_err()
    );
    let op = operator::operator(&live, &url).await;
    let keys = op
        .mcp_tool(
            &live,
            "list_account_agent_keys",
            json!({"address":BOB.to_ascii_uppercase()}),
        )
        .await
        .unwrap();
    assert_eq!(keys["items"].as_array().unwrap().len(), 1);
    let got = op
        .mcp_tool(
            &live,
            "set_account_password",
            json!({ "address": BOB, "password": "a much longer new passphrase" }),
        )
        .await
        .expect("reset");
    assert_eq!(got["ok"], true);
    assert!(
        live.audit_facts("account.password_reset.requested")
            .iter()
            .any(|row| row["actor"] == op.id && row["target"] == BOB)
    );
    assert_eq!(got["agent_keys_revoked"], 0);

    assert_eq!(sessions(&mut kevy), 0, "a session survived the reset");
    let me = |token: String| {
        let live = &live;
        async move { live.call(Method::GET, "/api/auth/me", &token, None).await.0 }
    };
    assert_eq!(me(bob).await, 401);
    assert_eq!(me(key).await, 200, "a routine reset keeps the keys");
}
