//! A conversation nobody holds is listed for the instance administrator and
//! deleted one at a time, after a recent management verification, leaving an
//! audit row. One somebody holds is refused with 409; nobody else reaches
//! either route.

mod live;
#[path = "live/management.rs"]
mod management;
#[path = "live/operator.rs"]
mod operator;

use mailrs_mailbox_kevy::{MessageArrival, UserMessageFacts, keys};
use reqwest::Method;

const ROOT: &str = "root@example.test";
const ADMIN: &str = "admin@example.test";
const ALICE: &str = "alice@example.test";
const PW: &str = "pw";

fn deliver(live: &live::Live, tid: &str, mid: &str) {
    let arrival = MessageArrival {
        thread_id: tid,
        user: ALICE,
        subject: "Subj",
        senders_csv: "other@z.test",
        latest_date: 1_790_000_000,
        latest_preview: "preview",
        category: "inbox",
        unread: true,
        is_own: false,
    };
    let payload =
        format!(r#"{{"message_id":"{mid}","sender":"other@z.test","thread_id":"{tid}"}}"#);
    let facts = UserMessageFacts {
        blob_ref: "1.M1.host",
        uid: 1,
        flags: 0,
        modseq: 1,
    };
    live.mailbox
        .deliver_message(&arrival, mid, payload.as_bytes(), &facts)
        .unwrap();
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn only_the_super_administrator_deletes_what_nobody_holds() {
    let (_service, url) = mailrs_test_docker::kevy::kevy_server().await;
    // SAFETY: the only test in this binary, before anything reads kevy
    unsafe {
        std::env::set_var("MAILRS_ADMIN_ORIGIN", operator::ORIGIN);
        std::env::set_var("MAILRS_KEVY_URL", &url)
    };
    let live = live::start(&url).await;
    for who in [ROOT, ADMIN, ALICE] {
        live.add_account(who, PW).await;
    }
    live.make_super(ROOT);
    live.grant(ADMIN, "admin.accounts").await;
    live.mailbox.ensure_thread_table();
    deliver(&live, "t-held@x.test", "m1@x.test");
    deliver(&live, "t-orphan@x.test", "m2@x.test");
    // what production has: the shared record outlived the account's rows
    let store = live.mailbox.store_ref();
    store
        .del(&[keys::user_message(ALICE, "m2@x.test").as_bytes()])
        .unwrap();
    store
        .del(&[keys::thread_user(ALICE, "t-orphan@x.test").as_bytes()])
        .unwrap();

    let root = live.login(ROOT, PW).await;
    let admin = live.login(ADMIN, PW).await;
    let alice = live.login(ALICE, PW).await;
    let list = "/api/admin/ownerless-threads";
    let orphan = "/api/admin/ownerless-threads/t-orphan@x.test";
    let held = "/api/admin/ownerless-threads/t-held@x.test";

    let operator = operator::operator(&live, &url).await;
    for who in [&root, &admin, &alice] {
        assert_eq!(live.call(Method::GET, list, who, None).await.0, 401);
        assert_eq!(live.call(Method::DELETE, orphan, who, None).await.0, 401);
    }

    let (status, got) = operator.call(&live, Method::GET, list, None).await;
    assert_eq!(status, 200, "{got}");
    assert_eq!(got["count"], 1, "{got}");
    // it looked at both conversations, the held one and the ownerless one
    assert!(got["scanned"].as_u64().unwrap_or(0) >= 2, "{got}");
    assert_eq!(got["items"][0]["thread_id"], "t-orphan@x.test");
    assert_eq!(got["items"][0]["id_prefix"], "t-orphan");
    assert_eq!(got["items"][0]["messages"], 1);

    let denied = live
        .http
        .delete(format!("{}{orphan}", live.base))
        .header("cookie", &operator.cookie)
        .header("origin", operator::ORIGIN)
        .send()
        .await
        .unwrap();
    assert_eq!(denied.status(), 403);
    let mut db = kevy_client::Connection::connect(&url).unwrap();
    let counter = mailrs_core_sidestate::keys::admin::AUDIT_LOG_COUNTER;
    let saved = db.get(counter).unwrap();
    db.set(counter, b"invalid counter").unwrap();
    assert_eq!(
        operator.call(&live, Method::DELETE, orphan, None).await.0,
        503
    );
    if let Some(saved) = saved {
        db.set(counter, &saved).unwrap();
    } else {
        db.del(&[counter]).unwrap();
    }
    assert_eq!(
        operator.call(&live, Method::GET, list, None).await.1["count"],
        1
    );
    assert_eq!(
        operator.call(&live, Method::DELETE, held, None).await.0,
        409
    );
    let (status, body) = operator.call(&live, Method::DELETE, orphan, None).await;
    assert_eq!(status, 200, "{body}");
    assert_eq!(body["messages"], 1);
    assert_eq!(
        operator.call(&live, Method::DELETE, orphan, None).await.0,
        404
    );

    let (_, got) = operator.call(&live, Method::GET, list, None).await;
    assert_eq!(got["count"], 0, "{got}");
    let log = live.audit_facts("ownerless_thread.delete");
    let rows: Vec<_> = log
        .iter()
        .filter(|r| r["target"] == "t-orphan@x.test")
        .collect();
    assert_eq!(rows.len(), 1, "{log:?}");
    let (_, session) = operator
        .call(&live, Method::GET, "/api/management/session", None)
        .await;
    assert_eq!(rows[0]["actor"], session["id"]);
    assert!(
        live.audit_facts("ownerless_thread.delete.requested")
            .iter()
            .any(|row| row["actor"] == session["id"] && row["target"] == "t-orphan@x.test")
    );
    assert_eq!(rows[0]["detail"], "messages=1");
    assert!(
        live.mailbox
            .get_thread_for_user(ALICE, "t-held@x.test")
            .unwrap()
            .is_some(),
        "the held conversation is untouched"
    );
}
