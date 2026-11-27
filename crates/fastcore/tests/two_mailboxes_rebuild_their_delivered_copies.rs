//! Rebuilding two deliveries of the same letter preserves each mailbox's IMAP identity.
use std::sync::Arc;

#[tokio::test]
async fn each_mailbox_recovers_its_own_file_and_uid() {
    let root = tempfile::tempdir().unwrap();
    // This test binary runs one mailbox-scanning test.
    unsafe { std::env::set_var("MAILRS_MAILDIR", root.path()) };
    let mailbox = mailrs_mailbox_kevy::KevyMailboxStore::new(Arc::new(
        kevy_embedded::Store::open(kevy_embedded::Config::default()).unwrap(),
    ));
    mailbox.ensure_thread_table();
    mailbox.ensure_admin_indexes();
    let state = Arc::new(mailrs_fastcore::FastcoreState::new(mailbox));
    let message = b"From: sender@example.test\r\nTo: alice@example.test, bob@example.test\r\nMessage-ID: <shared@example.test>\r\nSubject: Meeting\r\nDate: Fri, 14 Aug 2026 01:00:00 +0000\r\n\r\nSee you Monday.\r\n";
    let mut deliveries = Vec::new();
    for (name, uid) in [("alice", 17), ("bob", 42)] {
        let user = format!("{name}@example.test");
        state
            .mailbox
            .upsert_account(
                &user,
                &serde_json::json!({"address":user,"active":true}).to_string(),
            )
            .unwrap();
        let path = root.path().join("example.test").join(name);
        for leaf in ["cur", "new", "tmp"] {
            std::fs::create_dir_all(path.join(leaf)).unwrap();
        }
        let filename = mailrs_maildir::Maildir::open(&path)
            .deliver(message)
            .unwrap()
            .0;
        mailrs_uidlist::append(&path, uid, &filename).unwrap();
        assert!(mailrs_fastcore::self_heal_once(&state, &user).await);
        deliveries.push((user, uid, filename, path));
    }
    for (user, uid, filename, path) in deliveries {
        assert!(!mailrs_fastcore::self_heal_once(&state, &user).await);
        let bytes = state
            .mailbox
            .get_message_by_uid(&user, uid)
            .unwrap()
            .unwrap();
        let wire: mailrs_core_api::method::message::MessageWire =
            serde_json::from_slice(&bytes).unwrap();
        assert_eq!(wire.uid, uid);
        assert_eq!(wire.blob_ref, filename);
        let body = mailrs_maildir::Maildir::open(path)
            .fetch(&mailrs_maildir::MessageId(wire.blob_ref))
            .unwrap()
            .unwrap();
        assert_eq!(body, message);
    }
}
