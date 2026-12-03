//! The MCP alias tools and the admin REST routes are one surface: what one
//! writes the other lists, and a delete by source address from either side
//! is seen by both.

mod live;
#[path = "live/management.rs"]
mod management;
#[path = "live/operator.rs"]
mod operator;

use reqwest::Method;

const ADMIN: &str = "admin@example.test";

async fn rest_call(
    live: &live::Live,
    method: Method,
    path: &str,
    operator: &operator::Operator,
    body: Option<serde_json::Value>,
) -> (u16, serde_json::Value) {
    let mut request = operator.request(live, method, path);
    if let Some(body) = body {
        request = request.json(&body);
    }
    let response = request.send().await.unwrap();
    (
        response.status().as_u16(),
        response.json().await.unwrap_or_default(),
    )
}

async fn rest_rows(live: &live::Live, operator: &operator::Operator) -> serde_json::Value {
    let (status, body) = rest_call(live, Method::GET, "/api/admin/aliases", operator, None).await;
    assert_eq!(status, 200);
    body
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn mcp_alias_tools_read_and_write_what_rest_does() {
    let (_server, url) = mailrs_test_docker::kevy::kevy_server().await;
    // SAFETY: the only test in this binary, before anything reads kevy
    unsafe {
        std::env::set_var("MAILRS_KEVY_URL", &url);
        std::env::set_var("MAILRS_ADMIN_ORIGIN", operator::ORIGIN);
        std::env::set_var("MAILRS_LOCAL_DOMAINS", "boot.example.test");
    }
    let live = live::start(&url).await;
    let operator = operator::operator(&live, &url).await;
    live.add_account(ADMIN, "pw").await;
    live.grant(ADMIN, "admin.aliases").await;
    // listing domains is admin.domains
    live.grant(ADMIN, "admin.domains").await;
    let token = live.login(ADMIN, "pw").await;
    live.confirm(&token, "pw").await;
    let mut mcp = live.mcp(&token).await;

    for (name, args) in [
        ("list_aliases_admin", serde_json::json!({})),
        ("list_domains", serde_json::json!({})),
        (
            "add_alias",
            serde_json::json!({"source_address":"a@boot.example.test","target_address":ADMIN}),
        ),
        (
            "remove_alias",
            serde_json::json!({"source_address":"a@boot.example.test"}),
        ),
        (
            "add_domain",
            serde_json::json!({"name":"mailbox-denied.test"}),
        ),
        (
            "remove_domain",
            serde_json::json!({"name":"mailbox-denied.test"}),
        ),
    ] {
        assert!(
            mcp.tool(name, args).await.is_err(),
            "{name} accepted a mailbox session"
        );
    }
    let empty = operator
        .mcp_tool(&live, "list_aliases_admin", serde_json::json!({}))
        .await
        .expect("list");
    assert_eq!(empty, serde_json::json!({ "items": [] }));

    let unknown = serde_json::json!({"source_address":"@shop.test","target_address":ADMIN});
    let (status, error) = rest_call(
        &live,
        Method::POST,
        "/api/admin/aliases",
        &operator,
        Some(unknown.clone()),
    )
    .await;
    assert_eq!(status, 422);
    assert_eq!(error["code"], "alias_domain_not_hosted");
    assert!(
        operator
            .mcp_tool(&live, "add_alias", unknown)
            .await
            .is_err()
    );
    assert_eq!(rest_rows(&live, &operator).await, empty);
    assert!(
        !live
            .core
            .list_domains()
            .await
            .unwrap()
            .items
            .iter()
            .any(|row| row.name == "shop.test")
    );
    let configured =
        serde_json::json!({"source_address":"@boot.example.test","target_address":ADMIN});
    let (status, _) = rest_call(
        &live,
        Method::POST,
        "/api/admin/aliases",
        &operator,
        Some(configured),
    )
    .await;
    assert_eq!(status, 200);
    assert_eq!(
        live.mailbox
            .resolve_alias("incoming@boot.example.test")
            .unwrap()
            .as_deref(),
        Some(ADMIN)
    );
    assert!(
        !live
            .core
            .list_domains()
            .await
            .unwrap()
            .items
            .iter()
            .any(|row| row.name == "boot.example.test")
    );
    operator
        .mcp_tool(
            &live,
            "remove_alias",
            serde_json::json!({"source_address":"@boot.example.test"}),
        )
        .await
        .expect("remove catch-all");
    operator
        .mcp_tool(&live, "add_domain", serde_json::json!({"name":"shop.test"}))
        .await
        .unwrap();
    // written over MCP, listed by REST
    let added = operator
        .mcp_tool(
            &live,
            "add_alias",
            serde_json::json!({
                "source_address": "sales@shop.test",
                "target_address": "admin@example.test",
            }),
        )
        .await
        .expect("add");
    assert_eq!(added, serde_json::json!({ "id": "sales@shop.test" }));
    let row = serde_json::json!({
        "id": "sales@shop.test",
        "source_address": "sales@shop.test",
        "target_address": "admin@example.test",
        "domain": "shop.test",
    });
    assert_eq!(
        rest_rows(&live, &operator).await["items"],
        serde_json::json!([row])
    );

    // written over REST, listed by MCP with the same rows
    let (status, _) = rest_call(
        &live,
        Method::POST,
        "/api/admin/aliases",
        &operator,
        Some(serde_json::json!({
            "source_address": "help@shop.test",
            "target_address": "admin@example.test",
        })),
    )
    .await;
    assert_eq!(status, 200);
    let mut via_mcp = operator
        .mcp_tool(&live, "list_aliases_admin", serde_json::json!({}))
        .await
        .expect("list");
    let mut via_rest = rest_rows(&live, &operator).await;
    let by_source = |v: &mut serde_json::Value| {
        v["items"]
            .as_array_mut()
            .expect("items")
            .sort_by_key(|r| r["source_address"].as_str().unwrap_or("").to_string());
    };
    by_source(&mut via_mcp);
    by_source(&mut via_rest);
    assert_eq!(via_mcp, via_rest);
    assert_eq!(via_mcp["items"].as_array().map(Vec::len), Some(2));

    // The existing hosted domain is also visible to the MCP directory.
    let domains = live.core.list_domains().await.unwrap();
    assert!(domains.items.iter().any(|row| row.name == "shop.test"));

    let listed = operator
        .mcp_tool(&live, "list_domains", serde_json::json!({}))
        .await
        .expect("domain list");
    assert!(
        listed["domains"]
            .as_array()
            .unwrap()
            .iter()
            .any(|row| row["name"] == "shop.test")
    );

    // removed by source address over MCP; REST no longer lists it
    operator
        .mcp_tool(
            &live,
            "remove_alias",
            serde_json::json!({ "source_address": "sales@shop.test" }),
        )
        .await
        .expect("remove");
    let left = rest_rows(&live, &operator).await;
    assert_eq!(left["items"].as_array().map(Vec::len), Some(1));
    assert_eq!(left["items"][0]["source_address"], "help@shop.test");

    // an absent source is an error on both sides
    let missing = operator
        .mcp_tool(
            &live,
            "remove_alias",
            serde_json::json!({ "source_address": "sales@shop.test" }),
        )
        .await;
    assert!(missing.is_err(), "absent alias: {missing:?}");
    let (status, _) = rest_call(
        &live,
        Method::DELETE,
        "/api/admin/aliases/sales%40shop.test",
        &operator,
        None,
    )
    .await;
    assert_eq!(status, 404);

    // the old numeric id is not a parameter any more
    let by_id = operator
        .mcp_tool(&live, "remove_alias", serde_json::json!({ "id": 7 }))
        .await;
    assert!(by_id.is_err(), "numeric id refused: {by_id:?}");
    operator
        .mcp_tool(
            &live,
            "remove_domain",
            serde_json::json!({"name":"shop.test"}),
        )
        .await
        .unwrap();
    assert!(
        !live
            .core
            .list_domains()
            .await
            .unwrap()
            .items
            .iter()
            .any(|row| row.name == "shop.test")
    );
}
