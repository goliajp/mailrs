//! A message an IMAP client expunges leaves the index with its file: the
//! conversation lists one message fewer, and goes when it was the last.
//! Until this, the file went and the row stayed, so the web went on
//! listing a message nobody could open.

use std::path::Path;
use std::sync::Arc;

use super::{Imap, PASSWORD, USER, directory, state, tagged};
use crate::protocols::FastcoreDirectory;

const FIRST: &str = "Message-ID: <first@test>\r\nFrom: Ann <ann@far.test>\r\n\
To: alice@golia.example.test\r\nSubject: plans\r\n\
Date: Tue, 14 Nov 2023 10:00:00 +0000\r\n\r\nshall we?\r\n";
const SECOND: &str = "Message-ID: <second@test>\r\nIn-Reply-To: <first@test>\r\n\
References: <first@test>\r\nFrom: Ann <ann@far.test>\r\n\
To: alice@golia.example.test\r\nSubject: Re: plans\r\n\
Date: Tue, 14 Nov 2023 11:00:00 +0000\r\n\r\nstill on?\r\n";

/// `files` (name, bytes) delivered into the INBOX and indexed as the
/// drain indexes them.
fn delivered(root: &Path, files: &[(&str, &str)]) -> Arc<FastcoreDirectory> {
    let home = root.join("golia.example.test").join("alice");
    for leaf in ["cur", "new", "tmp"] {
        std::fs::create_dir_all(home.join(leaf)).unwrap();
    }
    let dir = directory(state(), root);
    for (name, raw) in files {
        std::fs::write(home.join("new").join(name), raw).unwrap();
        crate::ingest_delivered_file(&dir.state, USER, name, raw.as_bytes(), "INBOX", None);
    }
    dir
}

/// Delete the first message for good: an EXPUNGE in INBOX moves its
/// conversation to the Trash, and one there deletes it.
async fn expunge_first(dir: &Arc<FastcoreDirectory>) {
    let mut c = Imap::connect(dir).await;
    c.cmd(&format!("LOGIN {USER} \"{PASSWORD}\"")).await;
    for mailbox in ["INBOX", "Trash"] {
        c.cmd(&format!("SELECT {mailbox}")).await;
        c.cmd("STORE 1 +FLAGS.SILENT (\\Deleted)").await;
        let r = c.cmd("EXPUNGE").await;
        assert!(tagged(&r).contains("OK EXPUNGE completed"), "{r}");
    }
}

#[tokio::test]
async fn an_expunged_message_leaves_its_conversation() {
    let tmp = tempfile::tempdir().unwrap();
    let dir = delivered(
        tmp.path(),
        &[("1700000001.M1P1.h", FIRST), ("1700000002.M2P1.h", SECOND)],
    );
    let tid = "first@test";
    assert_eq!(
        dir.state
            .mailbox
            .user_thread_message_ids(USER, tid)
            .unwrap(),
        vec!["first@test", "second@test"]
    );

    expunge_first(&dir).await;

    assert_eq!(
        dir.state
            .mailbox
            .user_thread_message_ids(USER, tid)
            .unwrap(),
        vec!["second@test"]
    );
    let row = dir
        .state
        .mailbox
        .get_thread_for_user(USER, tid)
        .unwrap()
        .expect("the conversation stays");
    assert_eq!(row.count, 1);
    assert!(
        dir.state
            .mailbox
            .user_message_view(USER, "first@test")
            .unwrap()
            .is_none()
    );
}

#[tokio::test]
async fn expunging_the_only_message_takes_the_conversation() {
    let tmp = tempfile::tempdir().unwrap();
    let missing = "1700000000.M0P1.h";
    let dir = delivered(
        tmp.path(),
        &[(missing, FIRST), ("1700000001.M1P1.h", FIRST)],
    );
    // An earlier copy disappeared while its IMAP index entry survived.
    std::fs::remove_file(
        tmp.path()
            .join("golia.example.test/alice/new")
            .join(missing),
    )
    .unwrap();
    assert!(
        dir.state
            .mailbox
            .get_thread_for_user(USER, "first@test")
            .unwrap()
            .is_some()
    );

    expunge_first(&dir).await;

    assert!(
        dir.state
            .mailbox
            .get_thread_for_user(USER, "first@test")
            .unwrap()
            .is_none()
    );
}

#[tokio::test]
async fn trash_includes_each_filed_copy_of_a_reply() {
    let tmp = tempfile::tempdir().unwrap();
    let dir = delivered(
        tmp.path(),
        &[("1700000001.M1P1.h", FIRST), ("1700000002.M2P1.h", SECOND)],
    );
    let mut c = Imap::connect(&dir).await;
    c.cmd(&format!("LOGIN {USER} \"{PASSWORD}\"")).await;
    for command in [
        "SELECT INBOX",
        "CREATE Receipts",
        "COPY 2 Receipts",
        "STORE 2 +FLAGS.SILENT (\\Deleted)",
        "EXPUNGE",
    ] {
        let r = c.cmd(command).await;
        assert!(tagged(&r).contains(" OK "), "{command}: {r}");
    }
    for (folder, count) in [("INBOX", 0), ("Receipts", 0), ("Trash", 3)] {
        let r = c.cmd(&format!("EXAMINE {folder}")).await;
        assert!(r.contains(&format!("* {count} EXISTS")), "{folder}: {r}");
    }
    let r = c.cmd("UID SEARCH HEADER Message-ID second@test").await;
    let uids: Vec<_> = r
        .lines()
        .find_map(|line| line.strip_prefix("* SEARCH "))
        .unwrap()
        .split_whitespace()
        .collect();
    assert_eq!(uids.len(), 2, "{r}");
    assert_ne!(uids[0], uids[1], "{r}");
    c.cmd("SELECT Trash").await;
    c.cmd(&format!("UID STORE {} +FLAGS.SILENT (\\Deleted)", uids[0]))
        .await;
    let result = c.cmd(&format!("UID EXPUNGE {}", uids[0])).await;
    assert!(tagged(&result).contains(" OK "), "{result}");
    let r = c.cmd("UID SEARCH HEADER Message-ID second@test").await;
    assert!(
        r.lines()
            .any(|line| line == format!("* SEARCH {}", uids[1])),
        "{r}"
    );
}

/// The index lets go of a message before its file goes: when it cannot,
/// the file stays, and no row is left naming a file that is not there.
#[tokio::test]
async fn an_expunge_the_index_cannot_follow_keeps_the_file() {
    let tmp = tempfile::tempdir().unwrap();
    let home = tmp.path().join("golia.example.test").join("alice");
    let drafts = home.join(".Drafts");
    for leaf in ["cur", "new", "tmp"] {
        std::fs::create_dir_all(home.join(leaf)).unwrap();
        std::fs::create_dir_all(drafts.join(leaf)).unwrap();
    }
    let dir = directory(state(), tmp.path());
    let name = "1700000001.M1P1.h";
    let blob = format!(".Drafts/{name}");
    std::fs::write(drafts.join("new").join(name), FIRST).unwrap();
    crate::ingest_delivered_file(&dir.state, USER, &blob, FIRST.as_bytes(), "Drafts", None);
    // a second copy recorded in a folder that is no longer on disk: the
    // index cannot tell whether that copy is still there
    dir.state
        .mailbox
        .add_message_file(USER, "first@test", ".Gone/1700000002.M2P1.h")
        .unwrap();

    let mut c = Imap::connect(&dir).await;
    c.cmd(&format!("LOGIN {USER} \"{PASSWORD}\"")).await;
    c.cmd("SELECT Drafts").await;
    c.cmd("STORE 1 +FLAGS.SILENT (\\Deleted)").await;
    let r = c.cmd("EXPUNGE").await;

    let row = dir
        .state
        .mailbox
        .user_message_facts(USER, "first@test")
        .unwrap();
    let on_disk = mailrs_maildir::find(&home, &blob).unwrap().is_some();
    match row {
        Some(row) => {
            assert!(
                on_disk,
                "row names {} but its file is gone: {r}",
                row.blob_ref
            );
            assert!(tagged(&r).contains(" NO "), "{r}");
        }
        None => assert!(!on_disk, "{r}"),
    }
}
