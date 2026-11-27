use super::{Imap, PASSWORD, USER, directory, inbox, state, tagged};

#[tokio::test]
async fn unreadable_maildir_does_not_report_an_empty_or_partial_inbox() {
    let root = tempfile::tempdir().unwrap();
    let storage = root.path().join("maildir");
    std::fs::create_dir(&storage).unwrap();
    let directory = directory(state(), &storage);
    let mut client = Imap::connect(&directory).await;
    let login = client.cmd(&format!("LOGIN {USER} \"{PASSWORD}\"")).await;
    assert!(tagged(&login).contains(" OK "), "{login}");

    let empty = client.cmd("SELECT INBOX").await;
    assert!(
        empty.contains("* 0 EXISTS") && tagged(&empty).contains(" OK "),
        "{empty}"
    );
    let home = inbox(
        &storage,
        &["new/1700000000.first", "cur/1700000001.second:2,S"],
    );
    let ok = client.cmd("SELECT INBOX").await;
    assert!(ok.contains("* 2 EXISTS"), "{ok}");

    // One half of the folder can still be read.
    std::fs::rename(home.join("cur"), home.join("saved-cur")).unwrap();
    let partial = client.cmd("SELECT INBOX").await;
    assert!(tagged(&partial).contains(" NO "), "{partial}");
    assert!(!partial.contains(" EXISTS"), "{partial}");
    std::fs::rename(home.join("saved-cur"), home.join("cur")).unwrap();

    use mailrs_mail_protocols::backend::{Directory, Protocol};
    let absent = home.join(".Drafts");
    let saved = root.path().join("saved-drafts");
    std::fs::rename(&absent, &saved).unwrap();
    assert!(directory.open(USER, Protocol::Imap).await.is_err());
    assert!(!absent.exists());
    std::fs::rename(&saved, &absent).unwrap();

    let removed = root.path().join("removed-mailbox");
    std::fs::rename(&home, &removed).unwrap();
    assert!(directory.open(USER, Protocol::Imap).await.is_err());
    assert!(
        !home.exists(),
        "signing in recreated a missing indexed mailbox"
    );
    let missing = client.cmd("SELECT INBOX").await;
    assert!(tagged(&missing).contains(" NO "), "{missing}");
    std::fs::rename(&removed, &home).unwrap();

    let offline = root.path().join("offline");
    std::fs::rename(&storage, &offline).unwrap();
    let list = client.cmd("LIST \"\" \"*\"").await;
    assert!(tagged(&list).contains(" NO "), "{list}");
    let unavailable = client.cmd("SELECT INBOX").await;
    assert!(tagged(&unavailable).contains(" NO "), "{unavailable}");

    std::fs::rename(&offline, &storage).unwrap();
    let recovered = client.cmd("SELECT INBOX").await;
    assert!(
        recovered.contains("* 2 EXISTS") && tagged(&recovered).contains(" OK "),
        "{recovered}"
    );
}
