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
}
