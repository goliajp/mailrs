//! The MCP member tools take the group id the way `create_email_group`
//! returns it, a number, and still take the string form older callers send.

mod live;
#[path = "live/management.rs"]
mod management;
#[path = "live/operator.rs"]
mod operator;

use serde_json::json;

const ADMIN: &str = "admin@example.test";

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn member_tools_take_a_number_or_its_string() {
    let (_store, url) = mailrs_test_docker::kevy::kevy_server().await;
    // SAFETY: the only test in this binary, before anything reads kevy
    unsafe {
        std::env::set_var("MAILRS_KEVY_URL", &url);
        std::env::set_var("MAILRS_ADMIN_ORIGIN", operator::ORIGIN);
    }
    let live = live::start(&url).await;
    live.add_account(ADMIN, "pw").await;
    live.make_super(ADMIN);
    let token = live.login(ADMIN, "pw").await;
    live.confirm(&token, "pw").await;
    let mut mcp = live.mcp(&token).await;

    assert!(
        mcp.tool(
            "create_email_group",
            json!({"address":"desk@example.test","name":"Desk"})
        )
        .await
        .is_err()
    );
    let operator = operator::operator(&live, &url).await;
    let g = operator
        .mcp_tool(
            &live,
            "create_email_group",
            json!({ "address": "desk@example.test", "name": "Desk" }),
        )
        .await
        .expect("create");
    let id = g["id"].as_i64().expect("numeric id");
    let text = id.to_string();
    let groups = operator
        .mcp_tool(&live, "list_email_groups", json!({}))
        .await
        .unwrap();
    assert!(
        groups["items"]
            .as_array()
            .unwrap()
            .iter()
            .any(|row| row["id"] == id)
    );

    operator
        .mcp_tool(
            &live,
            "add_email_group_member",
            json!({ "group_id": id, "address": "a@example.test" }),
        )
        .await
        .expect("add with a number");
    operator
        .mcp_tool(
            &live,
            "add_email_group_member",
            json!({ "group_id": text, "address": "b@example.test" }),
        )
        .await
        .expect("add with a string");

    let members = |got: serde_json::Value| {
        let mut items: Vec<String> = got["items"]
            .as_array()
            .unwrap()
            .iter()
            .map(|v| v.as_str().unwrap().to_string())
            .collect();
        items.sort();
        items
    };
    let by_number = operator
        .mcp_tool(&live, "get_email_group_members", json!({ "id": id }))
        .await
        .expect("members by number");
    assert_eq!(members(by_number), ["a@example.test", "b@example.test"]);
    let by_string = operator
        .mcp_tool(&live, "get_email_group_members", json!({ "id": text }))
        .await
        .expect("members by string");
    assert_eq!(members(by_string), ["a@example.test", "b@example.test"]);

    operator
        .mcp_tool(
            &live,
            "remove_email_group_member",
            json!({ "group_id": id, "address": "a@example.test" }),
        )
        .await
        .expect("remove with a number");
    operator
        .mcp_tool(
            &live,
            "remove_email_group_member",
            json!({ "group_id": text, "address": "b@example.test" }),
        )
        .await
        .expect("remove with a string");
    let left = operator
        .mcp_tool(&live, "get_email_group_members", json!({ "id": id }))
        .await
        .expect("members after removal");
    assert!(members(left).is_empty());

    let bad = operator
        .mcp_tool(
            &live,
            "add_email_group_member",
            json!({ "group_id": "desk", "address": "c@example.test" }),
        )
        .await;
    assert!(bad.is_err(), "a group id that is not a number: {bad:?}");
}
