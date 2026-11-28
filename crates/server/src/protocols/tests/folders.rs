//! What a client asks about folders without opening them: STATUS, LSUB.

use mailrs_imap_proto::{astring, special_use_flag};

use super::Step;
use super::steps::{logout, signed_in, step};

// Archive and All Mail after the mailboxes, then the account's label
const FOLDERS: [&str; 9] = [
    "INBOX",
    "Drafts",
    "Junk",
    "Sent",
    "Trash",
    "Review",
    "Archive",
    "All Mail",
    super::harness::LABEL,
];

/// INBOX holds two messages, the first of them `\Seen`.
pub(super) fn status() -> Vec<Step> {
    let lsub: Vec<String> = FOLDERS
        .iter()
        .map(|n| {
            format!(
                "* LSUB (\\HasNoChildren{}) \"/\" {}\r\n",
                special_use_flag(n),
                astring(n)
            )
        })
        .chain(["f7 OK LSUB completed\r\n".to_string()])
        .collect();
    let mut steps = signed_in("f1");
    steps.extend([
        step(
            "f2 STATUS INBOX (MESSAGES RECENT UIDNEXT UIDVALIDITY UNSEEN HIGHESTMODSEQ)\r\n",
            &[
                "* STATUS INBOX (MESSAGES 2 RECENT 2 UIDNEXT 4 UIDVALIDITY * UNSEEN 1 HIGHESTMODSEQ *)\r\n",
                "f2 OK STATUS completed\r\n",
            ],
        ),
        step(
            "f3 STATUS Sent (MESSAGES UNSEEN)\r\n",
            &[
                "* STATUS Sent (MESSAGES 0 UNSEEN 0)\r\n",
                "f3 OK STATUS completed\r\n",
            ],
        ),
        step(
            "f4 STATUS \"inbox\" (MESSAGES)\r\n",
            &["* STATUS INBOX (MESSAGES 2)\r\n", "f4 OK STATUS completed\r\n"],
        ),
        step(
            "f5 STATUS Nowhere (MESSAGES)\r\n",
            &["f5 NO [NONEXISTENT] no such mailbox\r\n"],
        ),
        step(
            "f6 STATUS INBOX (MESSAGES SIZES)\r\n",
            &["f6 BAD unknown STATUS item SIZES\r\n"],
        ),
        step(
            "f7 LSUB \"\" \"*\"\r\n",
            &lsub.iter().map(String::as_str).collect::<Vec<_>>(),
        ),
        logout("f8"),
    ]);
    steps
}

/// Changing subscriptions affects LSUB while LIST still includes every folder.
pub(super) fn fixed() -> Vec<Step> {
    let cannot = "NO [CANNOT] folders cannot be deleted or renamed\r\n";
    let list: Vec<String> = FOLDERS
        .iter()
        .map(|n| {
            format!(
                "* LIST (\\HasNoChildren{}) \"/\" {}\r\n",
                special_use_flag(n),
                astring(n)
            )
        })
        .chain(["g8 OK LIST completed\r\n".to_string()])
        .collect();
    let mut steps = signed_in("g1");
    steps.extend([
        step(
            "g2b CREATE Work\r\n",
            &["g2b NO [ALREADYEXISTS] mailbox already exists\r\n"],
        ),
        step("g3 DELETE Sent\r\n", &[&format!("g3 {cannot}")]),
        step("g4 RENAME Sent Outbox\r\n", &[&format!("g4 {cannot}")]),
        step("g5 SUBSCRIBE Sent\r\n", &["g5 OK SUBSCRIBE completed\r\n"]),
        step(
            "g6 UNSUBSCRIBE \"Trash\"\r\n",
            &["g6 OK UNSUBSCRIBE completed\r\n"],
        ),
        step(
            "g7 SUBSCRIBE Nowhere\r\n",
            &["g7 NO [NONEXISTENT] no such mailbox\r\n"],
        ),
        step(
            "g8 LIST \"\" \"*\"\r\n",
            &list.iter().map(String::as_str).collect::<Vec<_>>(),
        ),
        logout("g8a"),
    ]);
    steps
}

pub(super) fn resubscribe() -> Vec<Step> {
    let mut steps = signed_in("g8b");
    steps.extend([
        step("g9 LSUB \"\" Trash\r\n", &["g9 OK LSUB completed\r\n"]),
        step(
            "g10 SUBSCRIBE Trash\r\n",
            &["g10 OK SUBSCRIBE completed\r\n"],
        ),
        step(
            "g11 LSUB \"\" Trash\r\n",
            &[
                "* LSUB (\\HasNoChildren \\Trash) \"/\" Trash\r\n",
                "g11 OK LSUB completed\r\n",
            ],
        ),
        logout("g12"),
    ]);
    steps
}

/// An ordinary client can file a message and read it after reconnecting.
pub(super) async fn create<D: mailrs_mail_protocols::backend::Directory>(dir: std::sync::Arc<D>) {
    use super::checks::{Client, code};
    let folder = "\"Project receipts\"";
    let mut client = Client::imap(dir.clone()).await;
    assert!(
        client
            .cmd("cf1", &format!("CREATE {folder}"))
            .await
            .contains("cf1 OK")
    );
    assert!(
        client
            .cmd("cf2", "CREATE \"project receipts\"")
            .await
            .contains("[ALREADYEXISTS]")
    );
    let message = super::script::message("receipt-47", "paid in full");
    let response = client.append("cf3", folder, "()", &message).await;
    let uid = code(&response, "[APPENDUID ").expect("APPEND to the new folder")[1].to_string();
    client.cmd("cf4", "LOGOUT").await;
    let mut client = Client::imap(dir.clone()).await;
    assert!(
        client
            .cmd("cf5", &format!("LIST \"\" {folder}"))
            .await
            .contains(folder)
    );
    assert!(
        client
            .cmd("cf6", &format!("SELECT {folder}"))
            .await
            .contains("* 1 EXISTS")
    );
    let reply = client
        .cmd("cf7", &format!("UID FETCH {uid} (BODY.PEEK[])"))
        .await;
    assert!(reply.contains(&message), "{reply}");
    // A rev1 client encodes 收据 in modified UTF-7, and quotes embedded quotes.
    let international = r#""&ZTZjbg- \"2026\"""#;
    assert!(
        client
            .cmd("cf8", &format!("CREATE {international}"))
            .await
            .contains("cf8 OK")
    );
    use mailrs_mail_protocols::backend::{Account, Protocol};
    let account = dir
        .open(super::harness::USER, Protocol::Imap)
        .await
        .unwrap()
        .unwrap();
    let names = account.mailbox_names().await.unwrap();
    assert!(names.iter().any(|n| n == r#"收据 "2026""#), "{names:?}");
    assert!(!names.iter().any(|n| n.contains("&ZTZjbg-")), "{names:?}");

    // Pre-upgrade stores used the wire spelling as the folder key. Keep its
    // UIDVALIDITY through a client rename into the Unicode namespace.
    assert!(account.create_folder("&ZTZjbg- 2025").await.unwrap());
    let old = client.cmd("legacy1", r#"EXAMINE "&ZTZjbg- 2025""#).await;
    let validity = code(&old, "UIDVALIDITY ").expect("old folder");
    assert!(
        client
            .cmd("legacy2", r#"RENAME "&ZTZjbg- 2025" "&ZTZjbg- 2024""#)
            .await
            .contains("legacy2 OK")
    );
    let new = client.cmd("legacy3", r#"EXAMINE "&ZTZjbg- 2024""#).await;
    assert_eq!(code(&new, "UIDVALIDITY ").unwrap(), validity);
    assert!(
        account
            .mailbox_names()
            .await
            .unwrap()
            .iter()
            .any(|n| n == "收据 2024")
    );
    let quota = client
        .cmd("cf9", &format!("GETQUOTAROOT {international}"))
        .await;
    assert!(
        quota.contains(&format!("* QUOTAROOT {international} \"\"\r\n")),
        "{quota}"
    );
    assert!(quota.contains("cf9 OK GETQUOTAROOT completed"), "{quota}");
    let missing = client.cmd("cf10", "GETQUOTAROOT MissingFolder").await;
    assert!(missing.contains("[NONEXISTENT]") && !missing.contains("* QUOTAROOT"));
    client.cmd("cf11", "LOGOUT").await;
    let mut client = Client::imap(dir).await;
    assert!(
        client
            .cmd("cf12", &format!("LIST \"\" {international}"))
            .await
            .contains(international)
    );
    assert!(
        client
            .cmd("cf13", &format!("SELECT {international}"))
            .await
            .contains("cf13 OK")
    );
}

/// A literal dotted folder can predate the nested one. Both retain their own mail.
pub(super) async fn hierarchy<D: mailrs_mail_protocols::backend::Directory>(
    dir: std::sync::Arc<D>,
) {
    use super::checks::{Client, code};
    let mut c = Client::imap(dir.clone()).await;
    let mut expected = Vec::new();
    for (folder, subject) in [("Filing.Client", "literal-dot"), ("Filing/Client", "child")] {
        let created = c.cmd("hc", &format!("CREATE {folder}")).await;
        assert!(created.contains("hc OK"), "{created}");
        let raw = super::script::message(subject, subject);
        let appended = c.append("ha", folder, "()", &raw).await;
        let uid = code(&appended, "[APPENDUID ").expect("new message")[1].to_owned();
        expected.push((folder, uid, raw));
    }
    c.cmd("hx", "LOGOUT").await;
    let mut c = Client::imap(dir).await;
    let parent = c.cmd("hl", r#"LIST "" Filing"#).await;
    assert!(
        parent.contains(r#"LIST (\Noselect \HasChildren) "/" Filing"#),
        "{parent}"
    );
    let children = c.cmd("hl", r#"LIST "" Filing/%"#).await;
    assert!(
        children.contains("Filing/Client") && !children.contains("Filing.Client"),
        "{children}"
    );
    for (folder, uid, raw) in expected {
        let selected = c.cmd("hs", &format!("SELECT {folder}")).await;
        assert!(selected.contains("* 1 EXISTS"), "{selected}");
        let fetched = c.cmd("hf", &format!("UID FETCH {uid} (BODY.PEEK[])")).await;
        assert!(fetched.contains(&raw), "{fetched}");
    }
}

/// A catalog rename must also preserve the real Maildir bodies already handed
/// to clients, including after the old directory name is used again.
pub(super) async fn read_renamed_tree<D: mailrs_mail_protocols::backend::Directory>(
    dir: std::sync::Arc<D>,
) {
    use super::checks::{Client, code};
    let mut c = Client::imap(dir.clone()).await;
    let original = super::script::message("original receipt", "before rename");
    let replacement = super::script::message("new receipt", "after rename");
    assert!(
        c.cmd("a", "CREATE Originals/Receipts")
            .await
            .contains("a OK")
    );
    let r = c
        .append("b", "Originals/Receipts", "(\\Flagged)", &original)
        .await;
    let ids = code(&r, "[APPENDUID ").unwrap();
    c.cmd("q", "LOGOUT").await;
    let mut operator = Client::imap(dir.clone()).await;
    for dest in ["Work", "Review", "Sent", "Originals/Child"] {
        let refused = operator.cmd("r", &format!("RENAME Originals {dest}")).await;
        assert!(refused.contains("r NO"), "{refused}");
    }
    let renamed = operator.cmd("r", "RENAME Originals Moved").await;
    assert!(renamed.contains("r OK"), "{renamed}");
    operator.cmd("q", "LOGOUT").await;
    let mut c = Client::imap(dir.clone()).await;
    assert!(
        c.cmd("c", "CREATE Originals/Receipts")
            .await
            .contains("c OK")
    );
    let r2 = c
        .append("d", "Originals/Receipts", "()", &replacement)
        .await;
    let ids2 = code(&r2, "[APPENDUID ").unwrap();
    assert_ne!(
        ids[0], ids2[0],
        "recreated mailbox needs a fresh UIDVALIDITY"
    );
    for (name, pair, body) in [
        ("Moved/Receipts", ids, original),
        ("Originals/Receipts", ids2, replacement),
    ] {
        let listing = c.cmd("s", &format!("SELECT {name}")).await;
        assert!(listing.contains("* 1 EXISTS"), "{listing}");
        assert_eq!(code(&listing, "[UIDVALIDITY ").unwrap()[0], pair[0]);
        let response = c
            .cmd("f", &format!("UID FETCH {} (FLAGS BODY.PEEK[])", pair[1]))
            .await;
        assert!(response.contains(&body), "{response}");
        if name.starts_with("Moved/") {
            assert!(response.contains("\\Flagged"), "{response}");
        }
    }
}

pub(super) async fn delete_tree_member<D: mailrs_mail_protocols::backend::Directory>(
    dir: std::sync::Arc<D>,
) {
    use super::checks::{Client, code};
    let mut c = Client::imap(dir.clone()).await;
    for name in ["Invoices", "Invoices/May"] {
        assert!(c.cmd("a", &format!("CREATE {name}")).await.contains("a OK"));
    }
    let body = super::script::message("paid invoice", "preserve this copy");
    let appended = c.append("b", "Invoices", "(\\Flagged)", &body).await;
    let src = code(&appended, "[APPENDUID ").unwrap();
    c.cmd("s", "SELECT Invoices").await;
    let copied = c
        .cmd("c", &format!("UID COPY {} Invoices/May", src[1]))
        .await;
    let target = code(&copied, "[COPYUID ").unwrap();
    assert!(c.cmd("x", "UNSELECT").await.contains("x OK"));
    assert!(c.cmd("d", "DELETE invoices").await.contains("d OK"));
    c.cmd("q", "LOGOUT").await;
    let mut c = Client::imap(dir).await;
    let parent = c.cmd("l", "LIST \"\" Invoices").await;
    assert!(
        parent.contains("\\Noselect") && parent.contains("\\HasChildren"),
        "{parent}"
    );
    assert!(c.cmd("s", "SELECT Invoices").await.contains("s NO"));
    let selected = c.cmd("s", "SELECT Invoices/May").await;
    assert!(selected.contains("* 1 EXISTS"), "{selected}");
    let fetched = c
        .cmd("f", &format!("UID FETCH {} (FLAGS BODY.PEEK[])", target[2]))
        .await;
    assert!(
        fetched.contains(&body) && fetched.contains("\\Flagged"),
        "{fetched}"
    );
    assert!(c.cmd("r", "CREATE Invoices").await.contains("r OK"));
    let empty = c.cmd("s", "SELECT Invoices").await;
    assert!(
        empty.contains("* 0 EXISTS") && !empty.contains(&format!("[UIDVALIDITY {}]", src[0])),
        "{empty}"
    );
}
