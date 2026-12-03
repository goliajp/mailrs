//! A mailbox administrator and a named operator use separate MCP transports.
mod live;
#[path = "live/management.rs"]
mod management;
#[path = "live/operator.rs"]
mod operator;

use serde_json::{Value, json};

const KEY: &str = "max_message_size_bytes";

fn setting(config: &Value) -> &Value {
    config["entries"]
        .as_array()
        .unwrap()
        .iter()
        .find(|entry| entry["key"] == KEY)
        .unwrap()
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn installation_tools_attribute_changes_and_remove_overrides() {
    let (_server, url) = mailrs_test_docker::kevy::kevy_server().await;
    // SAFETY: the only test in this isolated binary, before starting the service.
    unsafe {
        std::env::set_var("MAILRS_KEVY_URL", &url);
        std::env::set_var("MAILRS_ADMIN_ORIGIN", operator::ORIGIN);
    }
    let live = live::start(&url).await;
    let op = operator::operator(&live, &url).await;
    let address = "mailbox-admin@example.test";
    live.add_account(address, "pw").await;
    for permission in ["admin.greylist", "admin.system_config", "admin.accounts"] {
        live.grant(address, permission).await;
    }
    let token = live.login(address, "pw").await;
    live.confirm(&token, "pw").await;
    let mut mailbox = live.mcp(&token).await;
    let rule = json!({"address_or_domain":"sender@example.test","list_type":"whitelist"});
    for (name, args) in [
        ("get_system_config", json!({})),
        ("set_system_config", json!({"key":KEY,"value":"31457280"})),
        ("reset_system_config", json!({"key":KEY})),
        ("list_greylist_local", json!({})),
        ("greylist_local_add", rule.clone()),
        ("greylist_local_remove", json!({"id":1})),
    ] {
        assert!(
            mailbox.tool(name, args).await.is_err(),
            "{name} accepted a mailbox session"
        );
    }
    let call = |name: &'static str, args| op.mcp_tool(&live, name, args);
    let initial = call("get_system_config", json!({})).await.unwrap();
    assert!(
        call("set_system_config", json!({"key":KEY,"value":"bad-size"}))
            .await
            .is_err()
    );
    call("set_system_config", json!({"key":KEY,"value":"31457280"}))
        .await
        .unwrap();
    let rest: Value = op
        .request(&live, reqwest::Method::GET, "/api/admin/system-config")
        .send()
        .await
        .unwrap()
        .error_for_status()
        .unwrap()
        .json()
        .await
        .unwrap();
    assert_eq!(setting(&rest)["value"], "31457280");
    assert_eq!(setting(&rest)["updated_by"], op.id);
    assert!(
        live.audit_facts("system_config.set")
            .iter()
            .any(|r| r["actor"] == op.id
                && r["target"] == KEY
                && !r.to_string().contains("31457280"))
    );
    call("reset_system_config", json!({"key":KEY}))
        .await
        .unwrap();
    let reset = call("get_system_config", json!({})).await.unwrap();
    assert_eq!(setting(&reset), setting(&initial));
    let row = call("greylist_local_add", rule).await.unwrap();
    assert_eq!(row["created_by"], op.id);
    assert_eq!(row["list"], "white");
    assert_eq!(row["kind"], "email");
    let rows = call("list_greylist_local", json!({})).await.unwrap();
    assert!(rows["items"].as_array().unwrap().contains(&row));
    let id = json!({"id":row["id"]});
    call("greylist_local_remove", id.clone()).await.unwrap();
    assert!(call("greylist_local_remove", id).await.is_err());
}
