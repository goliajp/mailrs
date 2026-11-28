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
