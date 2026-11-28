//! A mailbox keeps one UIDVALIDITY and one vanished log however the
//! client spells its name.

use super::{Imap, PASSWORD, USER, directory, inbox, state};

#[tokio::test]
async fn inbox_in_any_case_is_one_mailbox() {
    let tmp = tempfile::tempdir().unwrap();
    inbox(tmp.path(), &[]);
    let dir = directory(state(), tmp.path());
    let store = dir.state.mailbox.store_ref();
    let key = format!("mailrs:user:{USER}:imap:uidvalidity:INBOX");
    store.set(key.as_bytes(), b"42").unwrap();
    crate::imap::backend::record_vanished(&dir.state, USER, "INBOX", 9, 5);

    let mut c = Imap::connect(&dir).await;
    c.cmd(&format!("LOGIN {USER} \"{PASSWORD}\"")).await;
    c.cmd("ENABLE QRESYNC").await;
    let r = c.cmd("SELECT inbox (QRESYNC (42 1))").await;

    assert!(r.contains("[UIDVALIDITY 42]"), "{r}");
    assert!(r.contains("* VANISHED (EARLIER) 9\r\n"), "{r}");
}

#[tokio::test]
async fn a_recreated_folder_gets_a_new_generation_and_an_invalid_destination_preserves_the_source()
{
    let tmp = tempfile::tempdir().unwrap();
    let source = inbox(tmp.path(), &["new/1700000001.M1P1.h"]);
    let dir = directory(state(), tmp.path());
    let key = format!("mailrs:user:{USER}:imap:uidvalidity:Receipts");
    let store = dir.state.mailbox.store_ref();
    store.set(key.as_bytes(), b"4000000000").unwrap();
    crate::imap::backend::record_vanished(&dir.state, USER, "Receipts", 19, 8);
    let mut c = Imap::connect(&dir).await;
    c.cmd(&format!("LOGIN {USER} \"{PASSWORD}\"")).await;
    assert!(c.cmd("CREATE Receipts").await.contains("OK CREATE"));
    c.cmd("ENABLE QRESYNC").await;
    let r = c.cmd("SELECT Receipts (QRESYNC (4000000001 1))").await;
    assert!(r.contains("[UIDVALIDITY 4000000001]"), "{r}");
    assert!(!r.contains("VANISHED"), "{r}");
    c.cmd("SELECT INBOX").await;
    store.set(key.as_bytes(), b"invalid").unwrap();
    let r = c.cmd("MOVE 1 Receipts").await;
    assert!(super::tagged(&r).contains(" NO "), "{r}");
    assert!(source.join("new/1700000001.M1P1.h").is_file());
    assert_eq!(
        std::fs::read_dir(source.join(".Receipts/new"))
            .unwrap()
            .count(),
        0
    );
    let r = c.cmd("SELECT Receipts").await;
    assert!(super::tagged(&r).contains(" NO "), "{r}");
    assert!(!r.contains("[UIDVALIDITY"), "{r}");
}

#[tokio::test]
async fn creating_a_nested_mailbox_separates_it_from_legacy_sieve_deliveries() {
    use mailrs_intake::Core;
    let tmp = tempfile::tempdir().unwrap();
    let root = tmp.path().to_str().unwrap();
    let home = inbox(tmp.path(), &[]);
    let dir = directory(state(), tmp.path());
    let core = crate::spool_drain::Fastcore::new(&dir.state, root);
    let old = core.fileinto_subfolder(USER, "Work/Client").unwrap();
    assert_eq!(old, ".Work.Client");
    assert!(
        mailrs_intake::maildir::deliver(root, USER, &old, "first", b"old mailbox", false).unwrap()
    );

    let mut c = Imap::connect(&dir).await;
    c.cmd(&format!("LOGIN {USER} \"{PASSWORD}\"")).await;
    assert!(c.cmd("CREATE Work/Client").await.contains("OK CREATE"));
    let nested = core.fileinto_subfolder(USER, "work/CLIENT").unwrap();
    assert_ne!(old, nested);
    assert!(
        mailrs_intake::maildir::deliver(root, USER, &nested, "first", b"nested mailbox", false)
            .unwrap()
    );
    assert_eq!(
        std::fs::read(home.join(&old).join("new/first")).unwrap(),
        b"old mailbox"
    );
    assert_eq!(
        std::fs::read(home.join(&nested).join("new/first")).unwrap(),
        b"nested mailbox"
    );
    assert_eq!(core.fileinto_subfolder(USER, "Work.Client").unwrap(), old);
    assert!(c.cmd("RENAME Work Filed").await.contains("OK RENAME"));
    assert_eq!(
        core.fileinto_subfolder(USER, "Filed/Client").unwrap(),
        nested
    );
    let recreated = core.fileinto_subfolder(USER, "Work/Client").unwrap();
    assert_ne!(recreated, old);
    assert_ne!(recreated, nested);
    assert_eq!(core.fileinto_subfolder(USER, "Work.Client").unwrap(), old);
}

#[tokio::test]
async fn sieve_uses_one_maildir_for_concurrent_case_variants_and_imap_rename() {
    use mailrs_intake::Core;
    let tmp = tempfile::tempdir().unwrap();
    let root = tmp.path().to_str().unwrap();
    let home = inbox(tmp.path(), &[]);
    let dir = directory(state(), tmp.path());
    let core = crate::spool_drain::Fastcore::new(&dir.state, root);
    let barrier = std::sync::Barrier::new(2);
    let resolve = |name: &str| {
        barrier.wait();
        core.fileinto_subfolder(USER, name).unwrap()
    };
    let (first, second) = std::thread::scope(|scope| {
        let first = scope.spawn(|| resolve("Receipts"));
        let second = scope.spawn(|| resolve("receipts"));
        (first.join().unwrap(), second.join().unwrap())
    });
    assert_eq!(first, second);
    let (folder, guard) = core.fileinto_delivery(USER, "Receipts", None).unwrap();
    assert_eq!(folder, first);
    let contender = std::fs::File::open(&home).unwrap();
    assert!(matches!(
        contender.try_lock(),
        Err(std::fs::TryLockError::WouldBlock)
    ));
    drop(guard);
    contender.try_lock().unwrap();
    drop(contender);
    assert!(
        mailrs_intake::maildir::deliver(root, USER, &first, "first", b"receipt", false).unwrap()
    );
    let mut c = Imap::connect(&dir).await;
    c.cmd(&format!("LOGIN {USER} \"{PASSWORD}\"")).await;
    assert!(c.cmd("SELECT RECEIPTS").await.contains("1 EXISTS"));
    assert!(c.cmd("RENAME receipts Filed").await.contains("OK RENAME"));
    assert_eq!(core.fileinto_subfolder(USER, "FILED").unwrap(), first);
    let reused = core.fileinto_subfolder(USER, "rEcEiPtS").unwrap();
    assert_ne!(reused, first);
    let old_maildir = mailrs_maildir::Maildir::open(home.join(&first));
    old_maildir
        .mark_processed(
            &mailrs_maildir::MessageId("first".into()),
            &[mailrs_maildir::Flag::Seen],
        )
        .unwrap();
    let (retry, guard) = core
        .fileinto_delivery(USER, "Receipts", Some("first"))
        .unwrap();
    assert_eq!(retry, first);
    assert!(
        mailrs_intake::maildir::deliver(root, USER, &retry, "first", b"receipt", true).unwrap()
    );
    drop(guard);
    let (unwritten, _) = core
        .fileinto_delivery(USER, "Receipts", Some("second"))
        .unwrap();
    assert_eq!(unwritten, reused);

    assert!(c.cmd("SELECT receipts").await.contains("0 EXISTS"));
    assert_eq!(
        std::fs::read(home.join(first).join("cur/first:2,S")).unwrap(),
        b"receipt"
    );
}

#[tokio::test]
async fn renaming_preserves_vanished_and_files_new_deliveries_by_the_visible_name() {
    use mailrs_intake::Core;
    let tmp = tempfile::tempdir().unwrap();
    let root = tmp.path().to_str().unwrap();
    inbox(tmp.path(), &[]);
    let dir = directory(state(), tmp.path());
    let core = crate::spool_drain::Fastcore::new(&dir.state, root);
    let mut c = Imap::connect(&dir).await;
    c.cmd(&format!("LOGIN {USER} \"{PASSWORD}\"")).await;
    assert!(c.cmd("CREATE Travel").await.contains("OK CREATE"));
    let generation = crate::imap::backend::uidvalidity(&dir.state, USER, "Travel", false).unwrap();
    crate::imap::backend::record_vanished(&dir.state, USER, "Travel", 19, 8);
    assert!(c.cmd("RENAME Travel Filed").await.contains("OK RENAME"));
    assert_eq!(core.fileinto_subfolder(USER, "Filed").unwrap(), ".Travel");
    // A delivery to the old name creates an independent physical mailbox.
    let reused = core.fileinto_subfolder(USER, "Travel").unwrap();
    assert_ne!(reused, ".Travel");
    assert_eq!(core.fileinto_subfolder(USER, "travel").unwrap(), reused);
    c.cmd("ENABLE QRESYNC").await;
    let selected = c
        .cmd(&format!("SELECT Filed (QRESYNC ({generation} 1))"))
        .await;
    assert!(selected.contains("* VANISHED (EARLIER) 19"), "{selected}");
    let fresh = c.cmd("SELECT Travel").await;
    assert!(
        !fresh.contains(&format!("[UIDVALIDITY {generation}]")),
        "{fresh}"
    );
}

#[tokio::test]
async fn a_failed_subtree_rename_keeps_every_child_in_its_original_location() {
    let tmp = tempfile::tempdir().unwrap();
    let home = inbox(tmp.path(), &[]);
    let dir = directory(state(), tmp.path());
    let mut c = Imap::connect(&dir).await;
    c.cmd(&format!("LOGIN {USER} \"{PASSWORD}\"")).await;
    for child in ["East", "West"] {
        assert!(
            c.cmd(&format!("CREATE Travel/{child}"))
                .await
                .contains("OK CREATE")
        );
    }
    let child = home.join(mailrs_intake::maildir::imap_subfolder("Travel/West"));
    let offline = tmp.path().join("offline");
    std::fs::rename(child.join("new"), &offline).unwrap();
    for regular_file in [false, true] {
        if regular_file {
            std::fs::write(child.join("new"), b"").unwrap();
        }
        for cmd in ["LIST \"\" *", "RENAME Travel Filed"] {
            let reply = c.cmd(cmd).await;
            assert!(super::tagged(&reply).contains(" NO "), "{reply}");
        }
    }
    std::fs::remove_file(child.join("new")).unwrap();
    std::fs::rename(&offline, child.join("new")).unwrap();
    for part in ["cur", "tmp"] {
        let path = child.join(part);
        std::fs::rename(&path, &offline).unwrap();
        let reply = c.cmd("RENAME Travel Filed").await;
        assert!(super::tagged(&reply).contains(" NO "), "{part}: {reply}");
        std::fs::rename(&offline, &path).unwrap();
        let list = c.cmd("LIST \"\" *").await;
        assert!(
            list.contains("Travel/East")
                && list.contains("Travel/West")
                && !list.contains("Filed/"),
            "{list}"
        );
    }
    let key = format!("mailrs:user:{USER}:imap:uidvalidity:Travel/West");
    let store = dir.state.mailbox.store_ref();
    let original = store.get(key.as_bytes()).unwrap().unwrap();
    store.set(key.as_bytes(), b"invalid").unwrap();
    assert!(super::tagged(&c.cmd("RENAME Travel Filed").await).contains(" NO "));
    let list = c.cmd("LIST \"\" *").await;
    assert!(
        list.contains("Travel/East") && list.contains("Travel/West") && !list.contains("Filed/"),
        "{list}"
    );
    store.set(key.as_bytes(), &original).unwrap();
    assert!(c.cmd("RENAME Travel Filed").await.contains("OK RENAME"));
    let list = c.cmd("LIST \"\" *").await;
    assert!(
        list.contains("Filed/East") && list.contains("Filed/West") && !list.contains("Travel/"),
        "{list}"
    );
}

#[tokio::test]
async fn first_imap_sessions_share_standard_folders_and_keep_an_existing_sent_folder() {
    let tmp = tempfile::tempdir().unwrap();
    let home = inbox(tmp.path(), &[]);
    mailrs_maildir::Maildir::create(home.join(".sent")).unwrap();
    mailrs_maildir::Maildir::create(home.join(".Spam")).unwrap();
    std::fs::write(
        home.join(".sent/new/1000000000.first"),
        b"Subject: prior mail\r\n\r\nhello",
    )
    .unwrap();
    let dir = directory(state(), tmp.path());
    let login = format!("LOGIN {USER} \"{PASSWORD}\"");
    let mut a = Imap::connect(&dir).await;
    let mut b = Imap::connect(&dir).await;
    let (one, two) = tokio::join!(a.cmd(&login), b.cmd(&login));
    for response in [one, two] {
        assert!(super::tagged(&response).contains(" OK "), "{response}");
    }
    let list = a.cmd("LIST \"\" *").await;
    for role in ["Sent", "Drafts", "Junk", "Trash"] {
        assert_eq!(list.matches(&format!("\\{role})")).count(), 1, "{list}");
        let selected = a.cmd(&format!("EXAMINE {role}")).await;
        let again = b.cmd(&format!("EXAMINE {role}")).await;
        let generation = |s: &str| {
            s.lines()
                .find(|l| l.contains("[UIDVALIDITY "))
                .unwrap()
                .to_owned()
        };
        assert_eq!(generation(&selected), generation(&again));
        assert!(
            selected.contains(if role == "Sent" {
                "* 1 EXISTS"
            } else {
                "* 0 EXISTS"
            }),
            "{selected}"
        );
    }
    assert!(list.lines().any(|line| line.ends_with(" sent")), "{list}");
    assert!(list.lines().any(|line| line.ends_with(" Spam")), "{list}");
    a.cmd("UNSUBSCRIBE Junk").await;
    let subscribed = a.cmd("LSUB \"\" *").await;
    assert!(!subscribed.contains("\\Junk)"), "{subscribed}");
}

#[tokio::test]
async fn a_selected_session_cannot_change_files_in_a_recreated_mailbox() {
    let tmp = tempfile::tempdir().unwrap();
    let home = inbox(tmp.path(), &[]);
    let dir = directory(state(), tmp.path());
    let mut stale = Imap::connect(&dir).await;
    let login = format!("LOGIN {USER} \"{PASSWORD}\"");
    stale.cmd(&login).await;
    assert!(stale.cmd("CREATE Work").await.contains("OK CREATE"));
    let old_file = "new/1700000000.same";
    let old_body = b"From: reader@example.test\r\nMessage-ID: <before@example.test>\r\nSubject: old\r\n\r\nold";
    std::fs::write(home.join(".Work").join(old_file), old_body).unwrap();
    crate::ingest_delivered_file(
        &dir.state,
        USER,
        ".Work/1700000000.same",
        old_body,
        "Work",
        None,
    );
    assert!(stale.cmd("SELECT Work").await.contains("1 EXISTS"));
    let mut all_mail = Imap::connect(&dir).await;
    all_mail.cmd(&login).await;
    let selected = all_mail.cmd("SELECT \"All Mail\"").await;
    assert!(selected.contains("1 EXISTS"), "{selected}");

    // Keep the old directory intact, as when an operator moves a damaged Maildir aside.
    std::fs::rename(home.join(".Work"), tmp.path().join("saved-work")).unwrap();
    let mut current = Imap::connect(&dir).await;
    current.cmd(&login).await;
    assert!(current.cmd("CREATE Work").await.contains("OK CREATE"));
    std::fs::write(
        home.join(".Work").join(old_file),
        b"Subject: new\r\n\r\nnew",
    )
    .unwrap();
    for cmd in [
        "FETCH 1 BODY.PEEK[TEXT]",
        "SEARCH BODY new",
        "STORE 1 +FLAGS (\\Deleted)",
        "COPY 1 Drafts",
        "MOVE 1 Drafts",
    ] {
        let response = stale.cmd(cmd).await;
        assert!(
            super::tagged(&response).contains(" NO "),
            "{cmd}: {response}"
        );
    }
    let stale_view = all_mail.cmd("FETCH 1 BODY.PEEK[TEXT]").await;
    assert!(super::tagged(&stale_view).contains(" NO "), "{stale_view}");
    assert!(current.cmd("SELECT Work").await.contains("1 EXISTS"));
    let fetched = current.cmd("FETCH 1 (FLAGS BODY.PEEK[TEXT])").await;
    assert!(
        fetched.contains("new") && !fetched.contains("\\Deleted"),
        "{fetched}"
    );
    assert!(current.cmd("SELECT Drafts").await.contains("0 EXISTS"));
}
