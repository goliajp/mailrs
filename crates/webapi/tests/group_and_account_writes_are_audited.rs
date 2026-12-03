//! Every write to an email group, a permission group or an account leaves
//! exactly one audit row naming the administrator, whether it came through
//! the admin REST routes or an MCP tool. Accounts are recorded by the core
//! that made or removed them; webapi passes the administrator along, so the
//! row is not written twice.

mod live;
#[path = "live/management.rs"]
mod management;
#[path = "live/operator.rs"]
mod operator;

use reqwest::Method;
use serde_json::{Value, json};

const ADMIN: &str = "admin@example.test";

fn rows() -> Vec<Value> {
    let mut c =
        kevy_client::Connection::connect(&std::env::var("MAILRS_KEVY_URL").unwrap()).unwrap();
    c.lrange(mailrs_core_sidestate::keys::admin::AUDIT_LOG, 0, -1)
        .unwrap()
        .iter()
        .map(|r| serde_json::from_slice::<Value>(r).unwrap())
        .collect()
}

/// The one row for `action` on `target` with `detail`, which must be by
/// the admin.
fn one_by(actor: &str, action: &str, target: &str, detail: &str) {
    let all = rows();
    let got: Vec<&Value> = all
        .iter()
        .filter(|r| r["action"] == action && r["target"] == target && r["detail"] == detail)
        .collect();
    assert_eq!(got.len(), 1, "{action} {target} {detail}: {all:#?}");
    assert_eq!(got[0]["actor"], actor, "{action} {target}");
}

/// The one row for `action` on `target`, whatever its detail, which must be
/// by the admin. A soft delete records the group it removed as its detail.
fn one_on(actor: &str, action: &str, target: &str) {
    let all = rows();
    let got: Vec<&Value> = all
        .iter()
        .filter(|r| r["action"] == action && r["target"] == target)
        .collect();
    assert_eq!(got.len(), 1, "{action} {target}: {all:#?}");
    assert_eq!(got[0]["actor"], actor, "{action} {target}");
}

/// How many rows `action` has in all, so a second row with another detail
/// cannot hide beside the one [`one`] found.
fn count(action: &str) -> usize {
    rows().iter().filter(|r| r["action"] == action).count()
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn group_and_account_writes_leave_one_row_each() {
    let (_server, url) = mailrs_test_docker::kevy::kevy_server().await;
    // SAFETY: the only test in this binary, before anything reads kevy
    unsafe {
        std::env::set_var("MAILRS_KEVY_URL", &url);
        std::env::set_var("MAILRS_ADMIN_ORIGIN", operator::ORIGIN);
    };
    let live = live::start(&url).await;
    let operator = operator::operator(&live, &url).await;
    live.core.add_domain("example.test").await.unwrap();
    live.add_account(ADMIN, "pw").await;
    live.make_super(ADMIN);
    let token = live.login(ADMIN, "pw").await;
    live.confirm(&token, "pw").await;
    let op = |method: Method, path: String, body: Option<Value>| {
        let (live, operator) = (&live, &operator);
        async move { operator.call(live, method, &path, body).await }
    };
    // email groups over REST
    let (status, g) = op(
        Method::POST,
        "/api/admin/email-groups".into(),
        Some(json!({ "address": "team@example.test", "domain": "example.test", "name": "Team" })),
    )
    .await;
    assert_eq!(status, 200, "{g}");
    let id = g["id"].as_i64().unwrap().to_string();
    let (status, _) = op(
        Method::POST,
        format!("/api/admin/email-groups/{id}/members"),
        Some(json!({ "address": "a@example.test" })),
    )
    .await;
    assert_eq!(status, 204);
    let (status, _) = op(
        Method::DELETE,
        format!("/api/admin/email-groups/{id}/members/a%40example.test"),
        None,
    )
    .await;
    assert_eq!(status, 204);
    let (status, _) = op(
        Method::DELETE,
        format!("/api/admin/email-groups/{id}"),
        None,
    )
    .await;
    assert_eq!(status, 204);
    one_by(&operator.id, "email_group.create", &id, "team@example.test");
    one_by(
        &operator.id,
        "email_group.member_add",
        &id,
        "a@example.test",
    );
    one_by(
        &operator.id,
        "email_group.member_remove",
        &id,
        "a@example.test",
    );
    one_on(&operator.id, "email_group.soft_deleted", &id);

    // email groups over MCP
    let mut mcp = live.mcp(&token).await;
    let g = operator
        .mcp_tool(
            &live,
            "create_email_group",
            json!({ "address": "desk@example.test", "name": "Desk" }),
        )
        .await
        .expect("create");
    let mid = g["id"].as_i64().unwrap();
    let member = json!({ "group_id": mid.to_string(), "address": "b@example.test" });
    operator
        .mcp_tool(&live, "add_email_group_member", member.clone())
        .await
        .expect("add member");
    operator
        .mcp_tool(&live, "remove_email_group_member", member)
        .await
        .expect("remove member");
    operator
        .mcp_tool(&live, "delete_email_group", json!({ "id": mid }))
        .await
        .expect("delete");
    let mid = mid.to_string();
    one_by(
        &operator.id,
        "email_group.create",
        &mid,
        "desk@example.test",
    );
    one_by(
        &operator.id,
        "email_group.member_add",
        &mid,
        "b@example.test",
    );
    one_by(
        &operator.id,
        "email_group.member_remove",
        &mid,
        "b@example.test",
    );
    one_on(&operator.id, "email_group.soft_deleted", &mid);

    // permission groups over REST
    let (status, pg) = op(
        Method::POST,
        "/api/admin/groups".into(),
        Some(json!({ "name": "ops" })),
    )
    .await;
    assert_eq!(status, 200, "{pg}");
    let pid = pg["id"].as_i64().unwrap().to_string();
    let (status, _) = op(
        Method::PUT,
        format!("/api/admin/groups/{pid}/permissions"),
        Some(json!({ "permissions": ["mail.read", "mail.send"] })),
    )
    .await;
    assert_eq!(status, 204);
    let (status, _) = op(
        Method::POST,
        format!("/api/admin/groups/{pid}/members"),
        Some(json!({ "address": ADMIN })),
    )
    .await;
    assert_eq!(status, 204);
    let (status, _) = op(
        Method::DELETE,
        format!("/api/admin/groups/{pid}/members/admin%40example.test"),
        None,
    )
    .await;
    assert_eq!(status, 204);
    live.add_account("d@example.test", "pw").await;
    // membership over MCP
    let member = json!({ "group_id": pid.parse::<i64>().unwrap(), "address": "d@example.test" });
    assert!(
        mcp.tool("add_account_to_group", member.clone())
            .await
            .is_err()
    );
    operator
        .mcp_tool(&live, "add_account_to_group", member.clone())
        .await
        .expect("add to group");
    operator
        .mcp_tool(&live, "remove_account_from_group", member)
        .await
        .expect("remove from group");
    let groups = operator
        .mcp_tool(&live, "list_groups", json!({}))
        .await
        .unwrap();
    assert!(
        groups["items"]
            .as_array()
            .unwrap()
            .iter()
            .any(|g| g["name"] == "ops")
    );
    let effective = operator
        .mcp_tool(
            &live,
            "get_account_permissions",
            json!({"address":"d@example.test"}),
        )
        .await
        .unwrap();
    assert_eq!(effective["address"], "d@example.test");
    let (status, _) = op(Method::DELETE, format!("/api/admin/groups/{pid}"), None).await;
    assert_eq!(status, 204);
    one_by(&operator.id, "group.create", &pid, "ops");
    one_by(
        &operator.id,
        "group.permissions_set",
        &pid,
        "mail.read,mail.send",
    );
    one_by(&operator.id, "group.member_add", &pid, ADMIN);
    one_by(&operator.id, "group.member_remove", &pid, ADMIN);
    one_by(&operator.id, "group.member_add", &pid, "d@example.test");
    one_by(&operator.id, "group.member_remove", &pid, "d@example.test");
    one_by(&operator.id, "group.delete", &pid, "");

    // accounts over REST, then over MCP
    let created = operator.request(&live, Method::POST, "/api/admin/accounts").json(&json!({
        "address":"dan@example.test","display_name":"Dan","password":"a long enough passphrase 1"
    })).send().await.unwrap();
    assert_eq!(created.status(), 204);
    let (status, _) = operator
        .call(
            &live,
            Method::DELETE,
            "/api/admin/accounts/dan%40example.test",
            None,
        )
        .await;
    assert_eq!(status, 204);
    let me: Value = operator
        .request(&live, Method::GET, "/api/management/session")
        .send()
        .await
        .unwrap()
        .json()
        .await
        .unwrap();
    let events = rows();
    let created = events
        .iter()
        .filter(|e| e["target"] == "dan@example.test" && e["action"] == "account.create")
        .collect::<Vec<_>>();
    assert_eq!(created.len(), 1);
    assert_eq!(created[0]["actor"], me["id"]);
    assert!(events.iter().any(|e| e["target"] == "dan@example.test"
        && e["action"] == "account.delete"
        && e["actor"] == me["id"]));
    operator
        .mcp_tool(
            &live,
            "create_account",
            json!({ "address": "eve@example.test", "display_name": "Eve",
                "password": "a long enough passphrase 2" }),
        )
        .await
        .expect("create account");
    operator
        .mcp_tool(
            &live,
            "remove_account",
            json!({ "address": "eve@example.test" }),
        )
        .await
        .expect("remove account");
    one_by(&operator.id, "account.create", "eve@example.test", "");
    one_by(&operator.id, "account.delete", "eve@example.test", "");

    // the admin's own account was made by the core directly, as `system`
    let totals = [
        ("email_group.create", 2),
        ("email_group.member_add", 2),
        ("email_group.member_remove", 2),
        ("email_group.soft_deleted", 2),
        ("group.create", 1),
        ("group.permissions_set", 1),
        ("group.member_add", 2),
        ("group.member_remove", 2),
        ("group.delete", 1),
        ("account.create", 4),
        ("account.delete", 2),
    ];
    for (action, n) in totals {
        assert_eq!(count(action), n, "{action}: {:#?}", rows());
    }
}
