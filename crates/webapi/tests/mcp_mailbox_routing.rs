//! Changing a sender grant takes effect on the mailbox's existing session.
mod live;
#[path = "live/management.rs"]
mod management;
#[path = "live/operator.rs"]
mod operator;
use reqwest::Method;
use serde_json::json;

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn management_controls_local_copies_and_sender_grants() {
    let (_server, url) = mailrs_test_docker::kevy::kevy_server().await;
    let maildir = tempfile::tempdir().unwrap();
    // SAFETY: isolated test binary, before starting the server.
    unsafe {
        std::env::set_var("MAILRS_KEVY_URL", &url);
        std::env::set_var("MAILRS_ADMIN_ORIGIN", operator::ORIGIN);
        std::env::set_var("MAILRS_MAILDIR", maildir.path());
    }
    let live = live::start(&url).await;
    let op = operator::operator(&live, &url).await;
    let owner = "employee@example.test";
    let peer = "service@example.test";
    live.add_account(owner, "pw").await;
    live.add_account(peer, "pw").await;
    live.grant(owner, "admin.accounts").await;
    let token = live.login(owner, "pw").await;
    live.confirm(&token, "pw").await;
    let mut mailbox = live.mcp(&token).await;
    let send = || {
        live.call(Method::POST, "/api/mail/send", &token, Some(json!({"from":peer,"to":["reader@partner.test"],"subject":"sender grant","body":"test"})))
    };
    let initial = send().await.0;
    assert!((400..500).contains(&initial));
    for (read, write, field) in [
        ("get_account_forwards", "set_account_forwards", "forward_to"),
        ("get_account_send_as", "set_account_send_as", "send_as"),
    ] {
        let address = json!({"address":owner});
        let grants = json!({"address":owner, (field):[peer]});
        assert!(mailbox.tool(read, address.clone()).await.is_err());
        assert!(mailbox.tool(write, grants.clone()).await.is_err());
        op.mcp_tool(&live, write, grants).await.unwrap();
        let current = op.mcp_tool(&live, read, address.clone()).await.unwrap();
        assert_eq!(current["address"], owner);
        assert_eq!(current[field], json!([peer]));
        if field == "send_as" {
            assert_eq!(send().await.0, 200);
        }
        op.mcp_tool(&live, write, json!({"address":owner,(field):[]}))
            .await
            .unwrap();
        assert_eq!(
            op.mcp_tool(&live, read, address).await.unwrap()[field],
            json!([])
        );
    }
    assert_eq!(send().await.0, initial);
    for action in ["account.forwards", "account.send_as"] {
        assert!(
            live.audit_facts(action)
                .iter()
                .any(|r| r["actor"] == op.id && r["target"] == owner && r["detail"] == peer)
        );
    }
}
