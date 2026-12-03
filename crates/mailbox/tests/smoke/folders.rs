use super::*;

#[tokio::test]
async fn renamed_folder_keeps_its_identity_and_a_missing_source_returns_an_error() {
    use mailrs_mailbox::MailboxStore;

    let (_container, pool) = setup_pg().await;
    seed_domain_account(&pool, USER).await;
    let store = PgMailboxStore::new(pool);
    let original = store.create_mailbox(USER, "Receipts").await.unwrap();
    MailboxStore::rename_mailbox(&store, USER, "Receipts", "Paid")
        .await
        .unwrap();
    assert!(
        MailboxStore::rename_mailbox(&store, USER, "Receipts", "Missing")
            .await
            .is_err()
    );
    assert!(store.get_mailbox(USER, "Missing").await.unwrap().is_none());
    let renamed = store.get_mailbox(USER, "Paid").await.unwrap().unwrap();
    assert_eq!(
        (renamed.id, renamed.uidvalidity),
        (original.id, original.uidvalidity)
    );
}

#[cfg(not(feature = "spg"))]
#[tokio::test]
async fn renaming_an_implicit_parent_preserves_descendants_and_rejects_collisions() {
    let (_container, pool) = setup_pg().await;
    seed_domain_account(&pool, USER).await;
    let store = PgMailboxStore::new(pool);
    for name in [
        "Tax/Receipts",
        "Tax/2026/May",
        "Tax.Receipts",
        "Taxes",
        "Old/Other",
    ] {
        store.create_mailbox(USER, name).await.unwrap();
    }
    let before = store
        .get_mailbox(USER, "Tax/Receipts")
        .await
        .unwrap()
        .unwrap();
    let uid = store
        .index_message(
            USER,
            "Tax/Receipts",
            ".Tax/receipt",
            USER,
            USER,
            "receipt",
            40,
            123,
            "<receipt@example.com>",
            "",
            "thread",
        )
        .await
        .unwrap();
    for invalid in ["OLD", "Tax/June", &"x".repeat(254)] {
        assert!(store.rename_mailbox(USER, "Tax", invalid).await.is_err());
        assert_eq!(
            store
                .get_mailbox(USER, "Tax/Receipts")
                .await
                .unwrap()
                .unwrap()
                .id,
            before.id
        );
    }
    // Let one row change before the second update fails.
    sqlx::query("ALTER TABLE mailboxes ADD CHECK (name <> 'Fail/2026/May')")
        .execute(store.pool())
        .await
        .unwrap();
    assert!(store.rename_mailbox(USER, "Tax", "Fail").await.is_err());
    assert!(
        store
            .get_mailbox(USER, "Fail/Receipts")
            .await
            .unwrap()
            .is_none()
    );
    assert_eq!(
        store
            .get_mailbox(USER, "Tax/Receipts")
            .await
            .unwrap()
            .unwrap()
            .id,
        before.id
    );
    assert!(store.rename_mailbox(USER, "tax", "Filed").await.unwrap());
    let after = store
        .get_mailbox(USER, "Filed/Receipts")
        .await
        .unwrap()
        .unwrap();
    assert_eq!(
        (after.id, after.uidvalidity),
        (before.id, before.uidvalidity)
    );
    let message = store.get_message(after.id, uid).await.unwrap().unwrap();
    assert_eq!(message.maildir_id, ".Tax/receipt");
    for name in ["Tax.Receipts", "Taxes", "Filed/2026/May", "Old/Other"] {
        assert!(
            store.get_mailbox(USER, name).await.unwrap().is_some(),
            "{name}"
        );
    }
    assert!(
        store
            .get_mailbox(USER, "Tax/2026/May")
            .await
            .unwrap()
            .is_none()
    );
}

/// A failure while forgetting message facts must preserve the entire folder.
#[cfg(not(feature = "spg"))]
#[tokio::test]
async fn folder_delete_rolls_back_and_keeps_facts_for_surviving_copies() {
    let (_container, pool) = setup_pg().await;
    seed_domain_account(&pool, USER).await;
    let store = PgMailboxStore::new(pool.clone());
    let folder = store.create_mailbox(USER, "Receipts").await.unwrap();
    store.create_mailbox(USER, "Archive").await.unwrap();
    for (name, file, mid) in [
        ("Receipts", "one", "<one@example.com>"),
        ("Receipts", "two", "<two@example.com>"),
        ("Archive", "copy", "<two@example.com>"),
    ] {
        store
            .index_message(
                USER, name, file, USER, USER, "receipt", 40, 123, mid, "", "thread",
            )
            .await
            .unwrap();
    }
    sqlx::raw_sql(
        "INSERT INTO ledger_messages SELECT 'alice@example.com', message_id,
             123, '', '', '', '', '', '', '' FROM messages GROUP BY message_id;
         CREATE TABLE retained_fact (owner TEXT, mid TEXT,
             FOREIGN KEY (owner, mid) REFERENCES ledger_messages(user_address, message_id));
         INSERT INTO retained_fact VALUES ('alice@example.com', '<one@example.com>')",
    )
    .execute(&pool)
    .await
    .unwrap();
    assert!(store.delete_mailbox(USER, "Receipts").await.is_err());
    assert_eq!(store.mailbox_status(folder.id).await.unwrap().0, 2);
    sqlx::query("DELETE FROM retained_fact")
        .execute(&pool)
        .await
        .unwrap();
    assert!(store.delete_mailbox(USER, "Receipts").await.unwrap());
    assert!(!store.delete_mailbox(USER, "Receipts").await.unwrap());
    let facts: Vec<String> = sqlx::query_scalar("SELECT message_id FROM ledger_messages")
        .fetch_all(&pool)
        .await
        .unwrap();
    assert_eq!(facts, ["<two@example.com>"]);
}

#[tokio::test]
async fn recreated_folder_outgrows_legacy_uidvalidity_after_upgrade() {
    let (_container, pool) = setup_pg().await;
    seed_domain_account(&pool, USER).await;
    // The archived wire generation 4,000,000,000 occupies a signed INTEGER.
    seed_mailbox(&pool, USER, "Receipts").await;
    sqlx::query("UPDATE mailboxes SET uidvalidity = $1 WHERE user_address = $2")
        .bind(4_000_000_000u32 as i32)
        .bind(USER)
        .execute(&pool)
        .await
        .unwrap();
    sqlx::raw_sql(include_str!(
        "../../../../scripts/migrate-074-mailbox-generations.sql"
    ))
    .execute(&pool)
    .await
    .unwrap();
    let store = PgMailboxStore::new(pool.clone());
    assert_eq!(
        store
            .create_mailbox(USER, "Receipts")
            .await
            .unwrap()
            .uidvalidity,
        4_000_000_000
    );
    assert!(store.delete_mailbox(USER, "Receipts").await.unwrap());
    assert!(store.create_imap_folder(USER, "Receipts").await.unwrap());
    assert!(!store.create_imap_folder(USER, "receipts").await.unwrap());
    assert_eq!(
        store
            .get_mailbox(USER, "Receipts")
            .await
            .unwrap()
            .unwrap()
            .uidvalidity,
        4_000_000_001
    );
    assert!(store.delete_mailbox(USER, "Receipts").await.unwrap());
    assert_eq!(
        store
            .create_mailbox(USER, "Receipts")
            .await
            .unwrap()
            .uidvalidity,
        4_000_000_002
    );
}

#[cfg(not(feature = "spg"))]
#[tokio::test]
async fn folder_cleanup_retries_without_reindexing_or_removing_a_surviving_body() {
    let (_container, pool) = setup_pg().await;
    seed_domain_account(&pool, USER).await;
    let store = PgMailboxStore::new(pool.clone());
    for folder in ["INBOX", "Filed", "Copies"] {
        store.create_mailbox(USER, folder).await.unwrap();
    }
    let tmp = tempfile::tempdir().unwrap();
    let root = tmp.path().to_str().unwrap();
    let home = tmp.path().join("example.com/alice");
    let md = mailrs_maildir::Maildir::create(&home).unwrap();
    let shared = md.deliver(b"Subject: shared\r\n\r\nreceipt").unwrap().0;
    let last = md.deliver(b"Subject: discarded\r\n\r\nold").unwrap().0;
    for (folder, file, mid) in [
        ("Filed", shared.clone(), "one"),
        ("Filed", last.clone(), "two"),
        ("Copies", format!("cur/{shared}:2,S"), "one"),
    ] {
        store
            .index_message(USER, folder, &file, USER, USER, mid, 50, 123, mid, "", mid)
            .await
            .unwrap();
    }
    assert!(store.delete_mailbox(USER, "Filed").await.unwrap());
    // A restarted process sees the committed cleanup even if the old process
    // stopped immediately after dropping the mailbox row.
    let restarted = PgMailboxStore::new(pool);
    assert!(
        restarted
            .finish_folder_cleanup(USER, |_| Err(std::io::Error::other("disk offline")))
            .await
            .is_err()
    );
    assert_eq!(restarted.pending_folder_cleanup().await.unwrap(), [USER]);
    let scan = restarted.reconcile_maildir(root, false).await.unwrap();
    assert_eq!((scan.repaired, scan.missing), (0, 0));
    let mut gone = Vec::new();
    restarted
        .finish_folder_cleanup(USER, |file| {
            std::fs::remove_file(mailrs_maildir::find(&home, file)?.unwrap())?;
            gone.push(file.to_owned());
            Ok(())
        })
        .await
        .unwrap();
    assert_eq!(gone, [last]);
    assert!(restarted.pending_folder_cleanup().await.unwrap().is_empty());
    assert_eq!(
        std::fs::read(mailrs_maildir::find(&home, &shared).unwrap().unwrap()).unwrap(),
        b"Subject: shared\r\n\r\nreceipt"
    );
    assert_eq!(
        restarted
            .reconcile_maildir(root, false)
            .await
            .unwrap()
            .repaired,
        0
    );
}

#[cfg(not(feature = "spg"))]
#[tokio::test]
async fn a_failed_source_delete_rolls_back_the_destination_copy_and_uid_reservation() {
    let (_container, pool) = setup_pg().await;
    seed_domain_account(&pool, USER).await;
    let store = PgMailboxStore::new(pool.clone());
    let src = store.create_mailbox(USER, "Source").await.unwrap();
    let dst = store.create_mailbox(USER, "Target").await.unwrap();
    let uid = store
        .index_message(
            USER, "Source", "file", USER, USER, "subject", 12, 123, "m", "", "m",
        )
        .await
        .unwrap();
    let msg = store.get_message(src.id, uid).await.unwrap().unwrap();
    sqlx::raw_sql("CREATE TABLE keep_source (msg BIGINT REFERENCES messages(id))")
        .execute(&pool)
        .await
        .unwrap();
    sqlx::query("INSERT INTO keep_source VALUES ($1)")
        .bind(msg.id)
        .execute(&pool)
        .await
        .unwrap();
    assert!(
        store
            .move_message(USER, src.id, uid, "Target", None)
            .await
            .is_err()
    );
    assert!(store.get_message(src.id, uid).await.unwrap().is_some());
    assert!(store.list_messages(dst.id, 0, 10).await.unwrap().is_empty());
    assert_eq!(
        store
            .get_mailbox(USER, "Target")
            .await
            .unwrap()
            .unwrap()
            .uidnext,
        dst.uidnext
    );
}

#[tokio::test]
async fn listing_a_uid_window_preserves_offset_limit_and_order() {
    let (_container, pool) = setup_pg().await;
    seed_domain_account(&pool, USER).await;
    let store = PgMailboxStore::new(pool);
    let folder = store.create_mailbox(USER, "Receipts").await.unwrap();
    let mut uids = Vec::new();
    for name in ["first", "second", "third"] {
        uids.push(
            store
                .index_message(
                    USER, "Receipts", name, USER, USER, name, 12, 123, name, "", name,
                )
                .await
                .unwrap(),
        );
    }
    for (offset, limit, expected) in [
        (0, 0, &uids[0..0]),
        (1, 1, &uids[1..2]),
        (1, u32::MAX, &uids[1..]),
        (3, u32::MAX, &uids[3..]),
    ] {
        let messages = store.list_messages(folder.id, offset, limit).await.unwrap();
        assert_eq!(messages.iter().map(|m| m.uid).collect::<Vec<_>>(), expected);
    }
}
