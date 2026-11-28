//! The sender's own copy of what they sent, filed by each core from the
//! same bytes: where it threads, how it reads back, and who joins the
//! contacts.

use mailrs_core_api::method::conversation::ListConversationsRequest;
use mailrs_core_api::types::ConversationFilter;

use super::ALICE;
use super::harness::{Cores, Diffs, FASTCORE_KEVY, PG_CORE_KEVY};

/// Ids, counters and file names each store mints for itself.
const MINTED: &[&str] = &[
    "id",
    "mailbox_id",
    "uid",
    "modseq",
    "created_at",
    "blob_ref",
];

const NEW: &[u8] = b"Date: Tue, 14 Nov 2023 22:40:00 +0000\r\n\
From: Alice <alice@example.test>\r\n\
To: Carol <carol@partner.test>\r\n\
Subject: Dinner?\r\n\
Message-ID: <sent1@example.test>\r\n\
MIME-Version: 1.0\r\n\
Content-Type: text/plain; charset=utf-8\r\n\
\r\n\
Are you free on Friday?\r\n";

/// A reply into the seeded two-message thread.
const REPLY: &[u8] = b"Date: Tue, 14 Nov 2023 22:50:00 +0000\r\n\
From: Alice <alice@example.test>\r\n\
To: Friend <friend@partner.test>\r\n\
Subject: Re: Hello\r\n\
Message-ID: <sent2@example.test>\r\n\
In-Reply-To: <m2@partner.test>\r\n\
References: <m2@partner.test>\r\n\
MIME-Version: 1.0\r\n\
Content-Type: text/plain; charset=utf-8\r\n\
\r\n\
Good to hear from you.\r\n";

pub(super) async fn run(c: &Cores, d: &mut Diffs) {
    let (fc, pg) = (&c.fastcore, &c.pg_core);
    let rcpts = vec![
        "Carol <carol@partner.test>".to_string(),
        "dave@partner.test".to_string(),
    ];
    let filed = d.both(
        "file_sent new conversation",
        fc.file_sent(ALICE, NEW, &rcpts).await,
        pg.file_sent(ALICE, NEW, &rcpts).await,
        &["blob_ref"],
    );
    if let Some((a, _)) = &filed {
        assert_eq!(a.thread_id, "sent1@example.test");
        assert!(a.blob_ref.starts_with(".Sent/"), "{}", a.blob_ref);
    }
    let reply = d.both(
        "file_sent reply",
        fc.file_sent(ALICE, REPLY, &["friend@partner.test".to_string()])
            .await,
        pg.file_sent(ALICE, REPLY, &["friend@partner.test".to_string()])
            .await,
        &["blob_ref"],
    );
    if let Some((a, _)) = &reply {
        assert_eq!(
            a.thread_id, "t-hello@partner.test",
            "the reply left its thread"
        );
    }

    for tid in ["sent1@example.test", "t-hello@partner.test"] {
        d.both(
            &format!("list_thread_messages {tid} after file_sent"),
            fc.list_thread_messages(ALICE, tid).await,
            pg.list_thread_messages(ALICE, tid).await,
            MINTED,
        );
    }
    d.both(
        "list_sent_messages after file_sent",
        fc.list_sent_messages(ALICE).await,
        pg.list_sent_messages(ALICE).await,
        MINTED,
    );
    let sent = ListConversationsRequest {
        filter: ConversationFilter {
            folder: Some("Sent".into()),
            limit: 50,
            ..Default::default()
        },
    };
    let rows = d.both(
        "list_conversations [Sent] after file_sent",
        fc.list_conversations(ALICE, &sent).await,
        pg.list_conversations(ALICE, &sent).await,
        MINTED,
    );
    if let Some((rows, _)) = rows {
        let row = rows
            .items
            .iter()
            .find(|r| r.thread_id == "sent1@example.test")
            .expect("the sent copy is in Sent");
        assert_eq!(row.unread_count, 0, "the sent copy is unread");
    }

    let contacts = |url: &str| {
        let mut conn = kevy_client::Connection::connect(url).expect("kevy");
        let mut flat = conn
            .hgetall(
                mailrs_core_sidestate::families::contact_cards::autocomplete_key(ALICE).as_bytes(),
            )
            .expect("contacts");
        flat.sort();
        flat
    };
    let (a, b) = (contacts(FASTCORE_KEVY), contacts(PG_CORE_KEVY));
    d.same("contacts after file_sent", &a, &b, &[]);
    assert!(
        a.iter().any(|v| v.as_slice() == b"dave@partner.test"),
        "the Bcc recipient is not a contact"
    );

    // in base64 just over axum's 2 MiB default, which each core's route
    // kept until a sent copy with a few megabytes attached was turned
    // away; no larger, as a debug pg-core under a full gate's load takes
    // longer than the client's 30 s to file 4 MB
    let mut large = b"Date: Tue, 14 Nov 2023 23:00:00 +0000\r\n\
From: Alice <alice@example.test>\r\n\
To: Carol <carol@partner.test>\r\n\
Subject: Report\r\n\
Message-ID: <sent-large@example.test>\r\n\
\r\n"
        .to_vec();
    large.extend(std::iter::repeat_n(b"QUFBQUFBQUFB\r\n".as_slice(), 120_000).flatten());
    let carol = ["carol@partner.test".to_string()];
    let (a, b) = (
        fc.file_sent(ALICE, &large, &carol).await,
        pg.file_sent(ALICE, &large, &carol).await,
    );
    assert!(
        a.is_ok() && b.is_ok(),
        "a core refused a sent copy over 2 MiB: fastcore {:?}, pg-core {:?}",
        a.as_ref().err(),
        b.as_ref().err()
    );
    d.both("file_sent a message larger than 2 MiB", a, b, &["blob_ref"]);

    // written from another address of hers (send-as, or mail imported
    // from an old mailbox): still her own send, so not in her Inbox
    let other_from = b"Date: Tue, 14 Nov 2023 23:10:00 +0000\r\n\
From: Alice <alice@oldmail.test>\r\n\
To: Carol <carol@partner.test>\r\n\
Subject: From my old address\r\n\
Message-ID: <sent-other-from@example.test>\r\n\
\r\n\
Still me.\r\n";
    d.both(
        "file_sent from another address",
        fc.file_sent(ALICE, other_from, &carol).await,
        pg.file_sent(ALICE, other_from, &carol).await,
        &["blob_ref"],
    );
    for folder in ["Inbox", "Sent"] {
        let req = ListConversationsRequest {
            filter: ConversationFilter {
                folder: Some(folder.into()),
                limit: 50,
                ..Default::default()
            },
        };
        let rows = d.both(
            &format!("list_conversations [{folder}] after a send from another address"),
            fc.list_conversations(ALICE, &req).await,
            pg.list_conversations(ALICE, &req).await,
            MINTED,
        );
        if let Some((rows, _)) = rows {
            let listed = rows
                .items
                .iter()
                .any(|r| r.thread_id == "sent-other-from@example.test");
            assert_eq!(listed, folder == "Sent", "{folder}: {:?}", rows.items);
        }
    }
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn filing_waits_for_the_original_mail_volume_on_both_cores() {
    let cores = super::harness::start_on(
        "mem://volume-filing-fastcore",
        "mem://volume-filing-postgres",
    )
    .await;
    let mut diffs = Diffs::default();
    super::accounts::seed(&cores, &mut diffs).await;
    assert!(diffs.0.is_empty(), "{:?}", diffs.0);
    let received = b"From: Carol <carol@partner.test>\r\nTo: alice@example.test\r\nMessage-ID: <incoming@partner.test>\r\nSubject: Receipt\r\n\r\nReceived.\r\n";
    for (client, root) in [
        (&cores.fastcore, &cores.fastcore_state.maildir_root),
        (&cores.pg_core, &cores.pg_core_state.maildir_root),
    ] {
        let original = tempfile::tempdir().unwrap();
        let offline = original.path().join("offline");
        std::fs::rename(root, &offline).unwrap();
        assert!(client.file_sent(ALICE, NEW, &[]).await.is_err());
        assert!(client.import_message(ALICE, received, None).await.is_err());
        assert!(!std::path::Path::new(root).exists());
        std::fs::rename(offline, root).unwrap();

        let sent = client.file_sent(ALICE, NEW, &[]).await.unwrap();
        let inbox = client.import_message(ALICE, received, None).await.unwrap();
        let folders = client.folder_status(ALICE).await.expect("folder status");
        for (name, unseen) in [("Sent", 0), ("INBOX", 1)] {
            let folder = folders.iter().find(|f| f.name == name).unwrap();
            assert_eq!((folder.total, folder.unseen), (1, unseen), "{name}");
            assert!(folder.uidnext > 1, "{name}");
        }
        for (filed, bytes) in [(sent, NEW), (inbox, received.as_slice())] {
            let home = std::path::Path::new(root).join("example.test/alice");
            let path = mailrs_maildir::find(home, &filed.blob_ref)
                .unwrap()
                .expect("filed message");
            assert_eq!(std::fs::read(path).unwrap(), bytes);
            assert_eq!(
                client
                    .list_thread_messages(ALICE, &filed.thread_id)
                    .await
                    .unwrap()
                    .items
                    .len(),
                1
            );
        }
    }
}
