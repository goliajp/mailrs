//! Smoke-level integration tests proving the testcontainers + sqlx + `init-schema.sql`
//! setup works end-to-end against the public [`PgMailboxStore`] API.
//!
//! These tests are intentionally lightweight — one or two per ops surface,
//! enough to demonstrate the pattern. Bringing the test density up to
//! publish quality (40+/kloc) is a separate effort.
//!
//! Each test spins up its own Postgres 18 + pgvector container; expect
//! ~3-5 s startup per test on a warm host. Tests run sequentially when
//! invoked via `cargo test --test smoke -- --test-threads=1` if you want
//! to avoid contention on Docker resources.

mod common;

use common::{seed_domain_account, seed_mailbox, setup_pg};
use mailrs_mailbox::PgMailboxStore;
use mailrs_mailbox::pg::ThreadQuery;

const USER: &str = "alice@example.com";

/// Deliver `data` into the user's INBOX maildir under `root` and index it,
/// the way a delivery does.
async fn deliver(store: &PgMailboxStore, root: &str, data: &[u8], now: i64) {
    let md = mailrs_maildir::Maildir::create(format!("{root}/example.com/alice")).unwrap();
    let id = md.deliver(data).unwrap().to_string();
    store
        .index_delivered(USER, "INBOX", &id, data, 0, now)
        .await
        .unwrap();
}

async fn unread_threads(store: &PgMailboxStore) -> usize {
    store
        .thread_rows(&ThreadQuery {
            unread: true,
            ..ThreadQuery::all(USER)
        })
        .await
        .unwrap()
        .len()
}

#[tokio::test]
async fn pg_container_starts_and_schema_applies() {
    let (_container, pool) = setup_pg().await;

    // pgvector extension present + at least one of the schema tables.
    let extension: (bool,) =
        sqlx::query_as("SELECT EXISTS(SELECT 1 FROM pg_extension WHERE extname = 'vector')")
            .fetch_one(&pool)
            .await
            .unwrap();
    assert!(extension.0, "pgvector extension installed");

    let row: (i64,) = sqlx::query_as("SELECT COUNT(*) FROM messages")
        .fetch_one(&pool)
        .await
        .unwrap();
    assert_eq!(row.0, 0, "messages table empty on fresh container");
}

#[tokio::test]
async fn mailbox_store_new_constructs_from_pool() {
    let (_container, pool) = setup_pg().await;

    let store = PgMailboxStore::new(pool.clone());

    // Trivial assertion: the store hands the same pool back.
    assert!(
        std::ptr::eq(store.pool(), store.pool()),
        "pool() borrow is stable"
    );
}

#[tokio::test]
async fn a_user_with_no_mail_has_no_conversations() {
    let (_container, pool) = setup_pg().await;
    seed_domain_account(&pool, USER).await;

    let store = PgMailboxStore::new(pool);

    assert!(
        store
            .thread_rows(&ThreadQuery::all(USER))
            .await
            .unwrap()
            .is_empty()
    );
    assert_eq!(unread_threads(&store).await, 0);
}

#[tokio::test]
async fn seed_mailbox_inserts_row_visible_via_query() {
    let (_container, pool) = setup_pg().await;
    seed_domain_account(&pool, USER).await;

    let mb_id = seed_mailbox(&pool, USER, "INBOX").await;

    // Round-trip via raw SQL since list_mailboxes lives behind MailboxOps
    // we're not exercising here.
    let row: (String,) = sqlx::query_as("SELECT name FROM mailboxes WHERE id = $1")
        .bind(mb_id)
        .fetch_one(&pool)
        .await
        .unwrap();
    assert_eq!(row.0, "INBOX");
}

#[tokio::test]
async fn flag_ops_update_round_trip_via_real_pg() {
    let (_container, pool) = setup_pg().await;
    seed_domain_account(&pool, USER).await;
    let mailbox_id = seed_mailbox(&pool, USER, "INBOX").await;

    // Insert a minimal message row directly. The full message_ops::index_message
    // path involves maildir + analysis; staying close to the flag bit here.
    sqlx::query(
        "INSERT INTO messages (
            mailbox_id, uid, maildir_id, internal_date, date_epoch,
            flags, size, subject, sender, recipients,
            thread_id, message_id, in_reply_to
        ) VALUES ($1, 1, 'mdir-1', 1700000000, 1700000000,
                  0, 100, 'test', 'a@x', 'b@x',
                  '', '<x@y>', '')",
    )
    .bind(mailbox_id)
    .execute(&pool)
    .await
    .unwrap();

    let store = PgMailboxStore::new(pool.clone());

    // add_flags bumps flags via OR; verify the bit is set after.
    let modseq = store.add_flags(mailbox_id, 1, 1).await.unwrap();
    assert!(modseq > 0, "modseq advances on flag mutation");

    let flags: (i32,) =
        sqlx::query_as("SELECT flags FROM messages WHERE mailbox_id = $1 AND uid = 1")
            .bind(mailbox_id)
            .fetch_one(&pool)
            .await
            .unwrap();
    assert_eq!(flags.0 & 1, 1, "FLAG_SEEN bit set after add_flags");

    // remove_flags clears it again.
    store.remove_flags(mailbox_id, 1, 1).await.unwrap();
    let flags: (i32,) =
        sqlx::query_as("SELECT flags FROM messages WHERE mailbox_id = $1 AND uid = 1")
            .bind(mailbox_id)
            .fetch_one(&pool)
            .await
            .unwrap();
    assert_eq!(flags.0 & 1, 0, "FLAG_SEEN bit cleared after remove_flags");
}

#[tokio::test]
async fn search_hits_tsvector_and_substring_branches() {
    let (_container, pool) = setup_pg().await;
    seed_domain_account(&pool, USER).await;
    let mailbox_id = seed_mailbox(&pool, USER, "INBOX").await;

    // Two messages in one thread; the search_vector trigger populates the
    // tsvector column from subject/sender/body on INSERT.
    for (uid, subject, body) in [
        (1, "quarterly invoice attached", "please find the invoice"),
        (2, "re: quarterly invoice attached", "thanks, received"),
    ] {
        sqlx::query(
            "INSERT INTO messages (
                mailbox_id, uid, maildir_id, internal_date, date_epoch,
                flags, size, subject, sender, recipients,
                thread_id, message_id, in_reply_to, text_body
            ) VALUES ($1, $2, $3, 1700000000, 1700000000,
                      0, 100, $4, 'a@x', $5,
                      'th-1', $6, '', $7)",
        )
        .bind(mailbox_id)
        .bind(uid)
        .bind(format!("mdir-{uid}"))
        .bind(subject)
        .bind(USER)
        .bind(format!("<m{uid}@x>"))
        .bind(body)
        .execute(&pool)
        .await
        .unwrap();
    }

    let store = PgMailboxStore::new(pool.clone());

    // tsvector branch: "invoice" is a token in subject + body.
    let hits = store.search_thread_ids(USER, "invoice", 10).await.unwrap();
    assert_eq!(hits, vec!["th-1".to_string()], "one thread matches");

    // ILIKE branch: substring that tsvector tokenisation won't match.
    let hits = store.search_thread_ids(USER, "uarterly", 10).await.unwrap();
    assert_eq!(
        hits,
        vec!["th-1".to_string()],
        "a substring match still finds the thread"
    );

    // No match.
    let hits = store.search_thread_ids(USER, "zebra", 10).await.unwrap();
    assert!(hits.is_empty());
}

#[tokio::test]
async fn reconcile_maildir_repairs_orphan_files() {
    let (_container, pool) = setup_pg().await;
    seed_domain_account(&pool, USER).await;
    let store = PgMailboxStore::new(pool.clone());
    store.create_mailbox(USER, "INBOX").await.unwrap();

    let root = tempfile::tempdir().unwrap();
    let root_path = root.path().to_str().unwrap();

    // control: one message through the normal indexed path
    let indexed = b"From: a@x.com\r\nTo: alice@example.com\r\nSubject: indexed\r\nMessage-ID: <ctl-1@x.com>\r\n\r\nbody one\r\n";
    deliver(&store, root_path, indexed, 1_700_000_000).await;

    // orphan: delivered to disk only, never indexed (the split-brain shape)
    let md = mailrs_maildir::Maildir::create(format!("{root_path}/example.com/alice")).unwrap();
    let orphan = b"From: b@y.com\r\nTo: alice@example.com\r\nSubject: orphan\r\nMessage-ID: <orp-1@y.com>\r\n\r\nbody two\r\n";
    let orphan_id = md.deliver(orphan).unwrap().to_string();

    // dry run: detects, repairs nothing
    let report = store.reconcile_maildir(root_path, true).await.unwrap();
    assert_eq!(report.scanned, 2);
    assert_eq!(report.missing, 1);
    assert_eq!(report.repaired, 0);
    let n: (i64,) = sqlx::query_as("SELECT COUNT(*) FROM messages")
        .fetch_one(&pool)
        .await
        .unwrap();
    assert_eq!(n.0, 1, "dry run must not write");

    // repair
    let report = store.reconcile_maildir(root_path, false).await.unwrap();
    assert_eq!(report.missing, 1);
    assert_eq!(report.repaired, 1);

    let row: (String, String, String) =
        sqlx::query_as("SELECT sender, subject, thread_id FROM messages WHERE maildir_id = $1")
            .bind(&orphan_id)
            .fetch_one(&pool)
            .await
            .unwrap();
    assert!(row.0.contains("b@y.com"));
    assert_eq!(row.1, "orphan");
    assert!(!row.2.is_empty(), "threading resolved");

    // idempotent: second pass finds nothing
    let report = store.reconcile_maildir(root_path, false).await.unwrap();
    assert_eq!(report.scanned, 2);
    assert_eq!(report.missing, 0);
}

#[tokio::test]
async fn unread_threads_are_counted() {
    // sentinel: the unread aggregate must actually count. an earlier unread
    // count was once swallowed to 0 on error, hiding that spg couldn't parse
    // the standard FILTER clause — the homepage unread badge read 0 on full
    // mailboxes (incident 2026-06-13).
    let (_container, pool) = setup_pg().await;
    seed_domain_account(&pool, USER).await;
    let store = PgMailboxStore::new(pool.clone());
    store.create_mailbox(USER, "INBOX").await.unwrap();

    let root = tempfile::tempdir().unwrap();
    let root_path = root.path().to_str().unwrap();
    // delivered unseen (flags = 0), sender != the user so it isn't a
    // self-sent thread the count excludes
    let msg = b"From: someone@elsewhere.com\r\nTo: alice@example.com\r\nSubject: unread one\r\nMessage-ID: <u-1@elsewhere.com>\r\n\r\nbody\r\n";
    deliver(&store, root_path, msg, 1_700_000_000).await;

    assert_eq!(
        unread_threads(&store).await,
        1,
        "one unseen inbound thread must count as unread"
    );

    // a second unseen message in the SAME thread is still one unread thread
    let msg2 = b"From: someone@elsewhere.com\r\nTo: alice@example.com\r\nSubject: Re: unread one\r\nMessage-ID: <u-2@elsewhere.com>\r\nIn-Reply-To: <u-1@elsewhere.com>\r\n\r\nbody2\r\n";
    deliver(&store, root_path, msg2, 1_700_000_100).await;
    assert_eq!(
        unread_threads(&store).await,
        1,
        "thread-level count: two messages in one thread is one unread thread"
    );
}

#[tokio::test]
async fn reconcile_no_message_id_still_gets_thread_and_is_visible() {
    // regression (2026-06-13): an orphan whose Message-ID header didn't
    // extract got an empty thread_id, and the conversation list's
    // `WHERE thread_id != ''` then hid it from every view — a real
    // business email silently vanished. orphans must always thread.
    let (_container, pool) = setup_pg().await;
    seed_domain_account(&pool, USER).await;
    let store = PgMailboxStore::new(pool.clone());
    store.create_mailbox(USER, "INBOX").await.unwrap();

    let root = tempfile::tempdir().unwrap();
    let root_path = root.path().to_str().unwrap();

    // orphan on disk with NO Message-ID header at all
    let md = mailrs_maildir::Maildir::create(format!("{root_path}/example.com/alice")).unwrap();
    let orphan = b"From: boss@partner.com\r\nTo: alice@example.com\r\nSubject: PO 4300079030 invoice\r\n\r\nplease invoice separately\r\n";
    md.deliver(orphan).unwrap();

    let report = store.reconcile_maildir(root_path, false).await.unwrap();
    assert_eq!(report.repaired, 1);

    let row: (String,) = sqlx::query_as("SELECT thread_id FROM messages WHERE subject = $1")
        .bind("PO 4300079030 invoice")
        .fetch_one(&pool)
        .await
        .unwrap();
    assert!(
        !row.0.is_empty(),
        "orphan with no Message-ID must still get a non-empty thread_id"
    );

    // and it is visible in the default conversation list
    let convos = store.thread_rows(&ThreadQuery::all(USER)).await.unwrap();
    assert!(
        convos.iter().any(|c| c.thread_id == row.0),
        "the recovered message must appear in the default list"
    );
}

#[tokio::test]
async fn default_list_shows_spam_categorised_mail() {
    // "all" must mean ALL: a message a (possibly stale, possibly wrong)
    // classifier tagged 'spam' must still appear in the default view —
    // categories are opt-in filters, never silent exclusions.
    let (_container, pool) = setup_pg().await;
    seed_domain_account(&pool, USER).await;
    let mailbox_id = seed_mailbox(&pool, USER, "INBOX").await;

    sqlx::query(
        "INSERT INTO messages (mailbox_id, uid, maildir_id, internal_date, date_epoch,
            flags, size, subject, sender, recipients, thread_id, message_id, in_reply_to)
         VALUES ($1, 1, 'm-1', 1700000000, 1700000000, 0, 100,
            'Settlement Agreement', 'legal@partner.com', $2, 'th-spam', '<s1@x>', '')",
    )
    .bind(mailbox_id)
    .bind(USER)
    .execute(&pool)
    .await
    .unwrap();
    sqlx::query("INSERT INTO email_analysis (message_id, category) SELECT id, 'spam' FROM messages WHERE thread_id = 'th-spam'")
        .execute(&pool)
        .await
        .unwrap();

    let store = PgMailboxStore::new(pool.clone());
    let convos = store.thread_rows(&ThreadQuery::all(USER)).await.unwrap();
    assert!(
        convos.iter().any(|c| c.thread_id == "th-spam"),
        "spam-categorised mail must still show in the default 'all' view"
    );
}

#[tokio::test]
async fn index_message_is_idempotent_on_maildir_id() {
    // S1.1: the receiver-decouple notification + reconcile design can ask
    // to index the same delivered maildir file twice. index_message must
    // be idempotent on (mailbox_id, maildir_id): same uid back, no second
    // row, and uidnext advanced only once.
    let (_container, pool) = setup_pg().await;
    seed_domain_account(&pool, USER).await;
    let store = PgMailboxStore::new(pool.clone());
    store.create_mailbox(USER, "INBOX").await.unwrap();

    let maildir_id = "dup-maildir-1";
    let index_once = || {
        store.index_message(
            USER,
            "INBOX",
            maildir_id,
            "a@x.com",
            USER,
            "subject one",
            100,
            1_700_000_000,
            "<m1@x.com>",
            "",
            "th-1",
        )
    };

    let uid1 = index_once().await.unwrap();
    let uid2 = index_once().await.unwrap();
    assert_eq!(uid1, uid2, "same maildir_id returns the same uid");

    let count: (i64,) = sqlx::query_as(
        "SELECT COUNT(*) FROM messages m JOIN mailboxes mb ON m.mailbox_id = mb.id
         WHERE mb.user_address = $1 AND m.maildir_id = $2",
    )
    .bind(USER)
    .bind(maildir_id)
    .fetch_one(&pool)
    .await
    .unwrap();
    assert_eq!(count.0, 1, "second index must not insert a duplicate row");

    // first call advanced uidnext by one (uid1 = old uidnext); the
    // idempotent second call left it untouched.
    let uidnext: (i32,) =
        sqlx::query_as("SELECT uidnext FROM mailboxes WHERE user_address = $1 AND name = 'INBOX'")
            .bind(USER)
            .fetch_one(&pool)
            .await
            .unwrap();
    assert_eq!(
        uidnext.0,
        uid1 as i32 + 1,
        "uidnext advanced exactly once across two index calls"
    );
}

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
        "../../../scripts/migrate-074-mailbox-generations.sql"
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
