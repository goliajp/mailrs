//! Reading someone else's mail through the audit routes and the audit MCP
//! tools leaves its audit row by the time the mail comes back.

mod live;
#[path = "live/management.rs"]
mod management;
#[path = "live/operator.rs"]
mod operator;

use reqwest::Method;

const ADMIN: &str = "admin@example.test";
const ALICE: &str = "alice@example.test";
const TID: &str = "t-1@partner.example";

fn rows(kv: &mut kevy_client::Connection) -> Vec<serde_json::Value> {
    kv.lrange(mailrs_core_sidestate::keys::admin::AUDIT_LOG, 0, -1)
        .expect("audit log")
        .iter()
        .map(|r| serde_json::from_slice(r).expect("row"))
        .collect()
}

fn has_row(rows: &[serde_json::Value], action: &str, detail: &str) -> bool {
    rows.iter().any(|r| {
        r["action"] == action
            && r["actor"] == ADMIN
            && r["target"] == ALICE
            && r["detail"] == detail
    })
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn each_audit_read_is_recorded_before_it_answers() {
    // SAFETY: the only test in this binary, before anything reads kevy
    let (_server, url) = mailrs_test_docker::kevy::kevy_server().await;
    unsafe {
        std::env::set_var("MAILRS_KEVY_URL", &url);
        std::env::set_var("MAILRS_ADMIN_ORIGIN", operator::ORIGIN);
    }
    let live = live::start(&url).await;
    let operator = operator::operator(&live, &url).await;
    live.add_account(ADMIN, "pw").await;
    live.add_account(ALICE, "pw").await;
    live.grant(ADMIN, "admin.accounts").await;
    // the audit reads are for a super administrator
    live.make_super(ADMIN);
    let admin = live.login(ADMIN, "pw").await;
    live.confirm(&admin, "pw").await;
    live.mailbox.ensure_thread_table();
    live.mailbox
        .record_message_arrival(&mailrs_mailbox_kevy::MessageArrival {
            category: "inbox",
            is_own: false,
            latest_date: 1_786_000_000,
            latest_preview: "private body fragment",
            senders_csv: "Friend <friend@partner.example>",
            subject: "hello",
            thread_id: TID,
            unread: true,
            user: ALICE,
        })
        .expect("arrival");
    let mut kv = kevy_client::Connection::connect(&url).expect("kevy");
    assert!(
        rows(&mut kv)
            .iter()
            .all(|r| !r["action"].as_str().unwrap_or("").starts_with("audit."))
    );

    let mailbox = live
        .core
        .ensure_account_identity(ALICE)
        .await
        .unwrap()
        .mailbox_id
        .0
        .to_string();
    let (status, directory) = operator
        .call(&live, Method::GET, "/api/admin/audit/accounts", None)
        .await;
    assert_eq!(status, 200);
    assert!(
        directory["items"]
            .as_array()
            .unwrap()
            .iter()
            .any(|account| account["address"] == ALICE)
    );
    assert!(
        rows(&mut kv)
            .iter()
            .any(|r| r["action"] == "audit.list_accounts" && r["actor"] == operator.id)
    );
    let (status, listed) = operator
        .call(
            &live,
            Method::GET,
            "/api/admin/audit/conversations?user=alice%40example.test",
            None,
        )
        .await;
    assert_eq!(status, 200);
    assert_eq!(listed["items"].as_array().map(Vec::len), Some(1));
    assert_eq!(listed["items"][0]["snippet"], "");
    assert!(!listed.to_string().contains("private body fragment"));
    let (status, detail) = operator
        .call(
            &live,
            Method::GET,
            &format!("/api/admin/audit/conversations/{TID}?user=alice%40example.test"),
            None,
        )
        .await;
    assert_eq!(status, 200);
    assert_eq!(detail["thread_id"], TID);
    assert_eq!(detail["snippet"], "");
    assert!(!detail.to_string().contains("private body fragment"));
    for (action, detail) in [
        ("audit.list_conversations", "via web"),
        ("audit.read_thread_metadata", TID),
    ] {
        assert!(rows(&mut kv).iter().any(|r| r["action"] == action
            && r["actor"] == operator.id
            && r["target"] == mailbox
            && r["detail"] == detail));
    }

    let (status, _) = live
        .call(
            Method::GET,
            &format!("/api/admin/audit/conversations/{TID}/messages?user=alice%40example.test"),
            &admin,
            None,
        )
        .await;
    assert_eq!(status, 200);
    assert!(has_row(&rows(&mut kv), "audit.read_thread", TID));

    let mut mcp = live.mcp(&admin).await;
    let before = rows(&mut kv).len();
    let metadata = mcp
        .tool(
            "audit_list_conversations",
            serde_json::json!({ "target_user": ALICE }),
        )
        .await
        .expect("audit_list_conversations");
    assert_eq!(metadata["items"][0]["snippet"], "");
    assert!(!metadata.to_string().contains("private body fragment"));
    let after = rows(&mut kv);
    assert_eq!(after.len(), before + 1);
    assert!(has_row(&after, "audit.list_conversations", "via mcp"));

    let key = mailrs_core_sidestate::keys::admin::AUDIT_LOG;
    kv.set(key, b"unwritable-list").unwrap();
    for path in [
        "/api/admin/audit/accounts",
        "/api/admin/audit/conversations?user=alice%40example.test",
    ] {
        let (status, body) = operator.call(&live, Method::GET, path, None).await;
        assert_eq!(status, 503);
        assert!(body.is_null());
    }
}
