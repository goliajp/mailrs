//! A read of someone else's mail that cannot be recorded does not happen:
//! with the network kevy (where the audit log lives) unreachable, every
//! audit read answers 503 and returns no mail, although the mail is there.

mod live;

#[path = "live/management.rs"]
mod management;
#[path = "live/operator.rs"]
mod operator;
use reqwest::Method;

const ALICE: &str = "alice@example.test";
const TID: &str = "t-1@partner.example";

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn an_audit_read_that_cannot_be_recorded_answers_503_and_no_mail() {
    let (store, url) = mailrs_test_docker::kevy::kevy_server().await;
    // SAFETY: this binary contains only this test.
    unsafe {
        std::env::set_var("MAILRS_KEVY_URL", &url);
        std::env::set_var("MAILRS_ADMIN_ORIGIN", operator::ORIGIN);
    }
    let live = live::start(&url).await;
    let admin = operator::operator(&live, &url).await;
    live.add_account(ALICE, "pw").await;
    live.mailbox.ensure_thread_table();
    live.mailbox
        .record_message_arrival(&mailrs_mailbox_kevy::MessageArrival {
            category: "inbox",
            is_own: false,
            latest_date: 1_786_000_000,
            latest_preview: "hello",
            senders_csv: "Friend <friend@partner.example>",
            subject: "hello",
            thread_id: TID,
            unread: true,
            user: ALICE,
        })
        .expect("arrival");
    let there = live
        .core
        .list_conversations(
            ALICE,
            &mailrs_core_api::method::conversation::ListConversationsRequest {
                filter: mailrs_core_api::types::ConversationFilter {
                    limit: 10,
                    ..Default::default()
                },
            },
        )
        .await
        .expect("core list");
    assert_eq!(there.items.len(), 1, "the mail is there to be read");

    let thread = format!("/api/admin/audit/conversations/{TID}");
    let mut requests = Vec::new();
    for (path, resource) in [
        ("/api/admin/audit/accounts".into(), None),
        (format!("/api/admin/audit/conversations?user={ALICE}"), None),
        (format!("{thread}?user={ALICE}"), None),
        (
            format!("{thread}/messages?user={ALICE}"),
            Some(serde_json::json!({"thread": TID})),
        ),
        (
            format!("/api/admin/audit/messages/1/raw?user={ALICE}"),
            Some(serde_json::json!({"raw": 1})),
        ),
    ] {
        let mut req = admin.request(&live, Method::GET, &path);
        if let Some(resource) = resource {
            let (status, grant) = admin.call(&live, Method::POST, "/api/management/audit-access",
                Some(serde_json::json!({"user":ALICE,"resource":resource,"reason":"outage test"}))).await;
            assert_eq!(status, 201, "{grant}");
            req = req.header("x-mailrs-audit-grant", grant["id"].as_str().unwrap());
        }
        requests.push((path, req));
    }
    store.stop().await.unwrap();
    for (path, req) in requests {
        let response = req.send().await.unwrap();
        assert_eq!(response.status(), 503, "{path}");
        let text = response.text().await.unwrap();
        assert!(
            !text.contains("friend@partner.example") && !text.contains("hello"),
            "{path}"
        );
    }
}
