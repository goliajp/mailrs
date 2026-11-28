//! A message moved out of a mailbox is reported vanished to a QRESYNC
//! client that was not connected when it went.

use super::{Imap, PASSWORD, USER, directory, inbox, state, tagged};

#[tokio::test]
async fn a_moved_message_is_vanished_from_the_source() {
    let tmp = tempfile::tempdir().unwrap();
    let home = inbox(
        tmp.path(),
        &["new/1700000001.M1P1.h", "new/1700000002.M2P1.h"],
    );
    for leaf in ["cur", "new", "tmp"] {
        std::fs::create_dir_all(home.join(".Trash").join(leaf)).unwrap();
    }
    let dir = directory(state(), tmp.path());
    let mut c = Imap::connect(&dir).await;
    c.cmd(&format!("LOGIN {USER} \"{PASSWORD}\"")).await;
    let r = c.cmd("SELECT INBOX").await;
    let uidvalidity = r
        .split("[UIDVALIDITY ")
        .nth(1)
        .and_then(|s| s.split(']').next())
        .unwrap()
        .to_string();
    let r = c.cmd("UID FETCH 1:* (UID)").await;
    assert!(r.contains("UID 1)") && r.contains("UID 2)"), "{r}");
    let r = c.cmd("UID MOVE 1 Trash").await;
    assert!(r.contains("* 1 EXPUNGE\r\n"), "{r}");
    assert!(tagged(&r).contains("OK MOVE completed"), "{r}");

    let mut later = Imap::connect(&dir).await;
    later.cmd(&format!("LOGIN {USER} \"{PASSWORD}\"")).await;
    later.cmd("ENABLE QRESYNC").await;
    let r = later
        .cmd(&format!("SELECT INBOX (QRESYNC ({uidvalidity} 1))"))
        .await;
    assert!(r.contains("* VANISHED (EARLIER) 1\r\n"), "{r}");
}

#[tokio::test]
async fn a_move_after_rename_is_reported_under_the_original_generation() {
    let tmp = tempfile::tempdir().unwrap();
    let home = inbox(tmp.path(), &[]);
    mailrs_maildir::Maildir::create(home.join(".Receipts")).unwrap();
    std::fs::write(
        home.join(".Receipts/new/1700000001.M1P1.h"),
        b"Message-ID: <receipt@test>\r\nSubject: receipt\r\n\r\npaid\r\n",
    )
    .unwrap();
    let dir = directory(state(), tmp.path());
    let mut c = Imap::connect(&dir).await;
    c.cmd(&format!("LOGIN {USER} \"{PASSWORD}\"")).await;
    let selected = c.cmd("SELECT Receipts").await;
    let generation = selected
        .split("[UIDVALIDITY ")
        .nth(1)
        .unwrap()
        .split(']')
        .next()
        .unwrap();
    assert!(c.cmd("RENAME Receipts Filed").await.contains("OK RENAME"));
    assert!(c.cmd("CREATE Receipts").await.contains("OK CREATE"));
    c.cmd("SELECT Filed").await;
    let moved = c.cmd("UID MOVE 1 INBOX").await;
    assert!(tagged(&moved).contains("OK MOVE completed"), "{moved}");
    let mut later = Imap::connect(&dir).await;
    later.cmd(&format!("LOGIN {USER} \"{PASSWORD}\"")).await;
    later.cmd("ENABLE QRESYNC").await;
    let delta = later
        .cmd(&format!("SELECT Filed (QRESYNC ({generation} 1))"))
        .await;
    assert!(delta.contains("* VANISHED (EARLIER) 1\r\n"), "{delta}");
}

#[tokio::test]
async fn unavailable_destination_keeps_the_source_until_move_can_finish() {
    let tmp = tempfile::tempdir().unwrap();
    let home = inbox(tmp.path(), &["new/1700000001.M1P1.h"]);
    let source = home.join("new/1700000001.M1P1.h");
    let original = std::fs::read(&source).unwrap();
    let dir = directory(state(), tmp.path());
    let mut client = Imap::connect(&dir).await;
    client.cmd(&format!("LOGIN {USER} \"{PASSWORD}\"")).await;
    assert!(client.cmd("CREATE Receipts").await.contains("OK CREATE"));
    client.cmd("SELECT INBOX").await;
    let folder = home.join(".Receipts");
    std::fs::rename(folder.join("cur"), folder.join("cur.offline")).unwrap();

    for command in ["UID COPY 1 Receipts", "UID MOVE 1 Receipts"] {
        let reply = client.cmd(command).await;
        assert!(tagged(&reply).contains(" NO "), "{reply}");
        assert!(!folder.join("cur").exists());
        assert_eq!(std::fs::read(&source).unwrap(), original);
        assert_eq!(std::fs::read_dir(folder.join("new")).unwrap().count(), 0);
    }

    std::fs::rename(folder.join("cur.offline"), folder.join("cur")).unwrap();
    let reply = client.cmd("UID MOVE 1 Receipts").await;
    assert!(tagged(&reply).contains("OK MOVE completed"), "{reply}");
    assert!(!source.exists());
    let copies: Vec<_> = std::fs::read_dir(folder.join("new")).unwrap().collect();
    assert_eq!(copies.len(), 1);
    assert_eq!(
        std::fs::read(copies[0].as_ref().unwrap().path()).unwrap(),
        original
    );
}

#[tokio::test]
async fn move_retires_the_source_from_the_conversation_index() {
    let tmp = tempfile::tempdir().unwrap();
    let home = inbox(tmp.path(), &[]);
    let dir = directory(state(), tmp.path());
    let mut c = Imap::connect(&dir).await;
    c.cmd(&format!("LOGIN {USER} \"{PASSWORD}\"")).await;
    assert!(c.cmd("CREATE Filed").await.contains("OK CREATE"));
    let raw = b"Subject: note\r\n\r\nbody without a Message-ID\r\n";
    let source = "1700000001.M1P1.h";
    std::fs::write(home.join("new").join(source), raw).unwrap();
    crate::ingest_delivered_file(&dir.state, USER, source, raw, "INBOX", None);
    let mid = mailrs_intake::headers::message_id_or_file_id(String::new(), source);
    let store = &dir.state.mailbox;
    assert!(store.user_message_facts(USER, &mid).unwrap().is_some());
    c.cmd("SELECT INBOX").await;
    let moved = c.cmd("UID MOVE 1:* Filed").await;
    assert!(tagged(&moved).contains("OK MOVE completed"), "{moved}");
    let file = std::fs::read_dir(home.join(".Filed/new"))
        .unwrap()
        .next()
        .unwrap()
        .unwrap();
    assert_eq!(std::fs::read(file.path()).unwrap(), raw);
    let destination = file.file_name().into_string().unwrap();
    let filed_mid = mailrs_intake::headers::message_id_or_file_id(String::new(), &destination);
    assert!(
        store
            .user_message_facts(USER, &filed_mid)
            .unwrap()
            .is_some()
    );
    assert!(store.user_message_facts(USER, &mid).unwrap().is_none());
}

#[tokio::test]
async fn deleting_a_parent_preserves_children_and_other_indexed_copies() {
    let tmp = tempfile::tempdir().unwrap();
    let home = inbox(tmp.path(), &[]);
    let dir = directory(state(), tmp.path());
    let mut c = Imap::connect(&dir).await;
    c.cmd(&format!("LOGIN {USER} \"{PASSWORD}\"")).await;
    for cmd in [
        "CREATE Receipts",
        "CREATE Receipts/Child",
        "RENAME Receipts Filed",
    ] {
        assert!(tagged(&c.cmd(cmd).await).contains(" OK "));
    }
    for (name, mid) in [("one", "only@test"), ("two", "shared@test")] {
        let raw = format!("Message-ID: <{mid}>\r\nSubject: receipt\r\n\r\n{name}\r\n");
        std::fs::write(home.join(".Receipts/new").join(name), raw.as_bytes()).unwrap();
        crate::ingest_delivered_file(
            &dir.state,
            USER,
            &format!(".Receipts/{name}"),
            raw.as_bytes(),
            "Filed",
            None,
        );
    }
    c.cmd("SELECT Filed").await;
    let copied = c.cmd("COPY 2 Filed/Child").await;
    assert!(tagged(&copied).contains(" OK "), "{copied}");
    let reply = c.cmd("DELETE Filed").await;
    assert!(tagged(&reply).contains("OK DELETE"), "{reply}");
    let store = &dir.state.mailbox;
    assert!(
        store
            .user_message_facts(USER, "only@test")
            .unwrap()
            .is_none()
    );
    let kept = store
        .user_message_facts(USER, "shared@test")
        .unwrap()
        .unwrap();
    assert!(
        mailrs_maildir::find(&home, &kept.blob_ref)
            .unwrap()
            .is_some()
    );
    assert!(!home.join(".Receipts").exists());
    assert!(c.cmd("CREATE Filed").await.contains("OK CREATE"));
    let stale = c.cmd("STORE 1 +FLAGS (\\Deleted)").await;
    assert!(tagged(&stale).contains(" NO "), "{stale}");
    let child = c.cmd("SELECT Filed/Child").await;
    assert!(child.contains("* 1 EXISTS"), "{child}");
}

#[tokio::test]
async fn login_finishes_a_detached_folder_after_copy_storage_recovers() {
    let tmp = tempfile::tempdir().unwrap();
    let home = inbox(tmp.path(), &["new/1700000001.M1P1.h"]);
    let dir = directory(state(), tmp.path());
    let mut c = Imap::connect(&dir).await;
    c.cmd(&format!("LOGIN {USER} \"{PASSWORD}\"")).await;
    for name in ["Old", "Keep"] {
        assert!(c.cmd(&format!("CREATE {name}")).await.contains("OK CREATE"));
        let raw = b"Message-ID: <stored@test>\r\nSubject: stored\r\n\r\nmail\r\n";
        std::fs::write(home.join(format!(".{name}/new/file")), raw).unwrap();
        crate::ingest_delivered_file(&dir.state, USER, &format!(".{name}/file"), raw, name, None);
    }
    let keep = home.join(".Keep");
    let offline = home.join("offline");
    std::fs::rename(&keep, &offline).unwrap();
    let reply = c.cmd("DELETE Old").await;
    assert!(tagged(&reply).contains(" NO "), "{reply}");
    assert!(!home.join(".Old").exists());
    let catalog = crate::imap::backend::catalog::Catalog::load(&home).unwrap();
    let staging = home.join(catalog.deleting.unwrap().staging);
    assert!(staging.join("maildir/new/file").is_file());
    let mut unaffected = Imap::connect(&dir).await;
    let login = unaffected
        .cmd(&format!("LOGIN {USER} \"{PASSWORD}\""))
        .await;
    assert!(tagged(&login).contains(" OK "), "{login}");
    let inbox = unaffected.cmd("SELECT INBOX").await;
    assert!(tagged(&inbox).contains(" OK "), "{inbox}");
    let read = unaffected.cmd("FETCH 1 BODY.PEEK[TEXT]").await;
    assert!(read.contains("body 0"), "{read}");
    let reuse = unaffected.cmd("CREATE Old").await;
    assert!(tagged(&reuse).contains(" NO "), "{reuse}");
    assert!(staging.join("maildir/new/file").is_file());
    std::fs::rename(offline, keep).unwrap();
    drop(c);

    let mut later = Imap::connect(&dir).await;
    assert!(tagged(&later.cmd(&format!("LOGIN {USER} \"{PASSWORD}\"")).await).contains(" OK "));
    assert!(!staging.exists());
    assert!(
        crate::imap::backend::catalog::Catalog::load(&home)
            .unwrap()
            .deleting
            .is_none()
    );
    assert_eq!(
        dir.state
            .mailbox
            .message_files(USER, "stored@test")
            .unwrap(),
        [".Keep/file"]
    );
    assert!(later.cmd("SELECT Keep").await.contains("* 1 EXISTS"));
    assert!(later.cmd("CREATE Old").await.contains("OK CREATE"));
}

#[cfg(all(feature = "abort-hook", unix))]
#[tokio::test]
async fn a_new_process_finishes_deletion_after_the_maildir_is_detached() {
    use std::os::unix::process::ExitStatusExt;
    const ROOT: &str = "MAILRS_TEST_DETACHED_FOLDER_ROOT";
    const ABORT: &str = "MAILRS_TEST_ABORT_DETACHED_FOLDER";
    if let Some(path) = std::env::var_os(ROOT) {
        let root = std::path::Path::new(&path);
        let db = root.join("kevy");
        std::fs::create_dir_all(&db).unwrap();
        let store =
            kevy_embedded::Store::open(kevy_embedded::Config::default().with_persist(db)).unwrap();
        let state = crate::FastcoreState::new(mailrs_mailbox_kevy::KevyMailboxStore::new(
            std::sync::Arc::new(store),
        ));
        let dir = directory(state, root);
        let mut c = Imap::connect(&dir).await;
        assert!(tagged(&c.cmd(&format!("LOGIN {USER} \"{PASSWORD}\"")).await).contains(" OK "));
        if std::env::var_os(ABORT).is_some() {
            assert!(c.cmd("CREATE Old").await.contains("OK CREATE"));
            let raw = b"Message-ID: <crash@test>\r\nSubject: receipt\r\n\r\nreceipt";
            std::fs::write(root.join("golia.example.test/alice/.Old/new/file"), raw).unwrap();
            crate::ingest_delivered_file(&dir.state, USER, ".Old/file", raw, "Old", None);
            assert!(
                dir.state
                    .mailbox
                    .user_message_facts(USER, "crash@test")
                    .unwrap()
                    .is_some()
            );
            c.cmd("DELETE Old").await;
            panic!("DELETE returned before interruption");
        }
        assert!(
            dir.state
                .mailbox
                .user_message_facts(USER, "crash@test")
                .unwrap()
                .is_none()
        );
        assert!(tagged(&c.cmd("SELECT Old").await).contains(" NO "));
        assert!(c.cmd("CREATE Old").await.contains("OK CREATE"));
        assert!(c.cmd("SELECT Old").await.contains("* 0 EXISTS"));
        return;
    }
    let tmp = tempfile::tempdir().unwrap();
    let home = inbox(tmp.path(), &[]);
    let run = |abort: bool| {
        let mut command = std::process::Command::new(std::env::current_exe().unwrap());
        command.args(["--exact", "protocols::tests::moves::a_new_process_finishes_deletion_after_the_maildir_is_detached"])
            .current_dir(tmp.path()).env(ROOT, tmp.path()).env_remove(ABORT);
        if abort {
            command.env(ABORT, "1");
        }
        command.status().unwrap()
    };
    assert_eq!(run(true).signal(), Some(6));
    let pending = crate::imap::backend::catalog::Catalog::load(&home)
        .unwrap()
        .deleting
        .unwrap();
    let staging = home.join(pending.staging);
    assert!(staging.join("maildir/new/file").is_file());
    assert!(!home.join(".Old").exists());
    assert!(run(false).success());
    assert!(!staging.exists());
}

#[tokio::test]
async fn moving_mail_back_assigns_a_new_uid_in_the_original_folder() {
    let tmp = tempfile::tempdir().unwrap();
    let home = inbox(tmp.path(), &[]);
    let source = "1700000001.M1P1.h";
    let raw = b"Message-ID: <receipt@example.test>\r\nSubject: receipt\r\n\r\npaid\r\n";
    std::fs::write(home.join("new").join(source), raw).unwrap();
    let dir = directory(state(), tmp.path());
    let mut c = Imap::connect(&dir).await;
    c.cmd(&format!("LOGIN {USER} \"{PASSWORD}\"")).await;
    assert!(c.cmd("CREATE Filed").await.contains("OK CREATE"));
    c.cmd("SELECT INBOX").await;
    assert!(c.cmd("UID SEARCH ALL").await.contains("* SEARCH 1\r\n"));
    for destination in ["Filed", "INBOX"] {
        let moved = c.cmd(&format!("UID MOVE 1:* {destination}")).await;
        assert!(tagged(&moved).contains("OK MOVE completed"), "{moved}");
        assert!(
            c.cmd(&format!("SELECT {destination}"))
                .await
                .contains("* 1 EXISTS")
        );
    }
    let inventory = c.cmd("UID SEARCH ALL").await;
    let uid: u32 = inventory
        .lines()
        .find_map(|line| line.strip_prefix("* SEARCH "))
        .unwrap()
        .parse()
        .unwrap();
    assert!(
        uid > 1,
        "a returning message reused its expunged UID: {inventory}"
    );
    let mut reconnected = Imap::connect(&dir).await;
    reconnected
        .cmd(&format!("LOGIN {USER} \"{PASSWORD}\""))
        .await;
    reconnected.cmd("SELECT INBOX").await;
    assert!(
        reconnected
            .cmd(&format!("UID FETCH {uid} (BODY.PEEK[])"))
            .await
            .contains("paid")
    );
    let indexed = dir
        .state
        .mailbox
        .get_message_by_uid(USER, uid)
        .unwrap()
        .unwrap();
    let wire: mailrs_core_api::method::message::MessageWire =
        serde_json::from_slice(&indexed).unwrap();
    assert_eq!(wire.uid, uid);
    assert_eq!(wire.message_id, "receipt@example.test");
}

#[tokio::test]
async fn cold_imap_index_preserves_the_uid_of_each_filed_copy() {
    let tmp = tempfile::tempdir().unwrap();
    let home = inbox(tmp.path(), &[]);
    let original = "1700000001.M1P1.h";
    let filed = "1700000002.M1P1.h";
    let raw = b"Message-ID: <same@example.test>\r\nSubject: receipt\r\n\r\npaid\r\n";
    for part in ["new", "cur", "tmp"] {
        std::fs::create_dir_all(home.join(".Filed").join(part)).unwrap();
    }
    std::fs::write(home.join("new").join(original), raw).unwrap();
    std::fs::write(home.join(".Filed/cur").join(format!("{filed}:2,S")), raw).unwrap();
    mailrs_uidlist::append_many(
        &home,
        &[
            (39, original),
            (41, original),
            (57, ".Filed/cur/1700000002.M1P1.h:2,S"),
            (83, "expunged"),
        ],
    )
    .unwrap();

    let dir = directory(state(), tmp.path());
    let mut client = Imap::connect(&dir).await;
    client.cmd(&format!("LOGIN {USER} \"{PASSWORD}\"")).await;
    for (folder, uid) in [("Filed", 57), ("INBOX", 41), ("Filed", 57)] {
        let selected = client.cmd(&format!("SELECT {folder}")).await;
        assert!(selected.contains("* 1 EXISTS"), "{selected}");
        let result = client.cmd("UID SEARCH ALL").await;
        assert!(
            result.contains(&format!("* SEARCH {uid}\r\n")),
            "{folder}: {result}"
        );
        let fetched = client.cmd(&format!("UID FETCH {uid} (BODY.PEEK[])")).await;
        assert!(fetched.contains("paid"), "{fetched}");
    }
    let copied = client.cmd("UID COPY 57 INBOX").await;
    assert!(tagged(&copied).contains(" OK [COPYUID "), "{copied}");
    client.cmd("SELECT INBOX").await;
    let result = client.cmd("UID SEARCH ALL").await;
    let ids: Vec<u32> = result
        .lines()
        .find_map(|s| s.strip_prefix("* SEARCH "))
        .unwrap()
        .split_whitespace()
        .map(|s| s.parse().unwrap())
        .collect();
    assert!(matches!(&ids[..], [41, next] if *next > 83), "{result}");
}
