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

#[tokio::test]
async fn folder_changes_do_not_replace_an_unavailable_account_maildir() {
    use mailrs_intake::Core;
    let root = tempfile::tempdir().unwrap();
    let mut state = state();
    state.maildir_root = root.path().to_str().unwrap().into();
    let directory = directory(state, root.path());
    let mut client = Imap::connect(&directory).await;
    let login = client.cmd(&format!("LOGIN {USER} \"{PASSWORD}\"")).await;
    assert!(tagged(&login).contains(" OK "), "{login}");
    assert!(client.cmd("CREATE Receipts").await.contains("OK CREATE"));
    let home = root.path().join("golia.example.test/alice");
    let offline = root.path().join("offline");
    let core = crate::spool_drain::Fastcore::new(&directory.state, root.path().to_str().unwrap());
    let store = crate::sent::Store(directory.state.clone());
    {
        use mailrs_intake::sent::SentStore;
        let (component, sent, guard) = store.open_sent_delivery(USER).unwrap();
        let contender = std::fs::File::open(&home).unwrap();
        assert_eq!(sent.path(), home.join(component));
        assert!(matches!(
            contender.try_lock(),
            Err(std::fs::TryLockError::WouldBlock)
        ));
        drop(guard);
        contender.try_lock().unwrap();
    }
    let body = b"From: sender@example.test\r\nMessage-ID: <offline@test>\r\n\r\nnotes";
    // This mailbox has signed in but has never received a UID.
    for path in [
        home.join("tmp"),
        home.join("cur"),
        home.join("new"),
        home.clone(),
    ] {
        std::fs::rename(&path, &offline).unwrap();
        for command in ["CREATE Travel", "RENAME Receipts Filed"] {
            let reply = client.cmd(command).await;
            assert!(tagged(&reply).contains(" NO "), "{reply}");
        }
        if path == home {
            for command in ["LIST \"\" \"*\"", "SELECT INBOX"] {
                let reply = client.cmd(command).await;
                assert!(tagged(&reply).contains(" NO "), "{reply}");
                assert!(!reply.contains(" EXISTS"), "{reply}");
            }
        }
        assert!(!core.prepare_inbox(USER));
        assert!(core.fileinto_subfolder(USER, "Travel").is_err());
        assert!(mailrs_intake::import::file(&store, USER, body, None).is_err());
        assert!(mailrs_intake::sent::file(&store, USER, body, &[]).is_err());
        assert!(!path.exists());
        std::fs::rename(&offline, path).unwrap();
    }
    for folder in [".Receipts", ".Sent"] {
        for leaf in ["tmp", "cur", "new"] {
            let path = home.join(folder).join(leaf);
            std::fs::rename(&path, &offline).unwrap();
            assert!(
                core.fileinto_subfolder(USER, &folder[1..].to_lowercase())
                    .is_err()
            );
            assert!(!path.exists());
            std::fs::rename(&offline, path).unwrap();
        }
    }
    std::fs::rename(home.join(".Sent"), &offline).unwrap();
    assert!(core.fileinto_subfolder(USER, "Sent").is_err());
    assert!(!home.join(".Sent").exists());
    std::fs::rename(&offline, home.join(".Sent")).unwrap();
    assert!(
        client
            .cmd("RENAME Receipts Filed")
            .await
            .contains("OK RENAME")
    );
    assert!(core.prepare_inbox(USER));
    assert!(mailrs_intake::import::file(&store, USER, body, None).is_ok());
    std::fs::rename(home.join(".Receipts"), &offline).unwrap();
    assert!(core.fileinto_subfolder(USER, "Filed").is_err());
    assert!(!home.join(".Filed").exists());
    std::fs::rename(&offline, home.join(".Receipts")).unwrap();
    assert_eq!(core.fileinto_subfolder(USER, "Filed").unwrap(), ".Receipts");
}
