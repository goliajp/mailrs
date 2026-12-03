//! The PostgreSQL report follows per-reader categories across page boundaries.
#![cfg(not(feature = "spg"))]

use crate::core_rpc::{CoreRpcState, handlers::spoof_landing::report};
use axum::extract::State;
use std::sync::Arc;

#[tokio::test]
async fn spoof_landing_counts_logical_messages_across_folders_and_pages() {
    let (_db, pool) = super::real_pg_sync::start_pg().await;
    sqlx::raw_sql(
        "INSERT INTO domains (name) VALUES ('example.test');
         INSERT INTO accounts (address,domain) VALUES ('a@example.test','example.test');
         INSERT INTO mailboxes (id,user_address,name,uidvalidity,uidnext,highest_modseq)
           VALUES (1,'a@example.test','INBOX',1,131,1),(2,'a@example.test','Junk',1,3,1);
         INSERT INTO messages (mailbox_id,uid,maildir_id,internal_date,thread_id,message_id)
           SELECT 1,n,'copy-' || n,100,'thread-a','mid-' || n FROM generate_series(1,130) n;
         INSERT INTO messages (mailbox_id,uid,maildir_id,internal_date,thread_id,message_id)
           VALUES (2,1,'copy-1',101,'thread-a','mid-1'),(2,2,'absent',102,'thread-b','other');",
    )
    .execute(&pool)
    .await
    .unwrap();
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path().join("example.test/a");
    for sub in ["cur", "new", "tmp"] {
        std::fs::create_dir_all(root.join(sub)).unwrap();
    }
    let raw = b"Authentication-Results: mx.example.test; dmarc=fail\r\nReceived: from smtp by mx.example.test with ESMTP\r\nFrom: author@example.test\r\n\r\nText";
    for n in 1..=130 {
        std::fs::write(root.join(format!("new/copy-{n}")), raw).unwrap();
    }
    let state = Arc::new(CoreRpcState {
        #[cfg(feature = "spg")]
        attachment_backlog_lock: Default::default(),
        mailbox: Arc::new(mailrs_mailbox::PgMailboxStore::new(pool.clone())),
        domain: Arc::new(crate::domain_store::DomainStore::new(
            Some(pool.clone()),
            None,
        )),
        pool,
        maildir_root: dir.path().to_str().unwrap().into(),
        net_url: None,
        event_bus: crate::event_bus::EventBus::new(64),
        authserv_id: Some("mx.example.test".into()),
    });
    let result = serde_json::to_value(report(State(state)).await.unwrap().0).unwrap();
    assert_eq!(result["messages_scanned"], 131);
    assert_eq!(result["file_unreadable"], 1);
    assert_eq!(result["forged_hosted_domain"], 130);
    assert_eq!(result["landed_by_category"]["spam"], 130);
    assert_eq!(result["not_filed_as_junk_samples"], serde_json::json!([]));
}
