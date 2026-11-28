//! Restart the real spool drain between the filed Maildir write and indexing.
use std::{os::unix::process::ExitStatusExt, path::Path, process::Command, sync::Arc};

use mailrs_core::spool::{SPOOL_SCHEMA_VERSION, SpoolEnvelope, encode_spool_blob};

use super::{FastcoreState, Imap, PASSWORD, USER, directory, tagged};

const FILENAME: &str = "1790000000.M1P1.filed";
const BODY: &[u8] = b"From: sender@example.test\r\nMessage-ID: <filed-retry@example.test>\r\nSubject: receipt\r\nX-Mailrs-Test-Abort: yes\r\n\r\nOrder 37\r\n";
const CHILD_ROOT: &str = "MAILRS_TEST_FILED_RESTART_ROOT";

#[tokio::test]
async fn filed_copy_survives_process_abort_and_imap_rename() {
    if let Some(root) = std::env::var_os(CHILD_ROOT) {
        run_child(Path::new(&root)).await;
        return;
    }
    let root = tempfile::tempdir().unwrap();
    let spool = root.path().join("spool/incoming/new");
    std::fs::create_dir_all(&spool).unwrap();
    let maildir = root.path().join("maildir");
    std::fs::create_dir(&maildir).unwrap();
    let envelope = SpoolEnvelope {
        reverse_path: "sender@example.test".into(),
        forward_paths: vec![USER.into()],
        is_authenticated: false,
        auth_user: None,
        conn_id: 1,
        target_folder: "INBOX".into(),
        received_at: 1_790_000_000,
        fraud_verdict: None,
        sandbox_ns: None,
        schema_version: SPOOL_SCHEMA_VERSION,
    };
    std::fs::write(spool.join(FILENAME), encode_spool_blob(&envelope, BODY)).unwrap();
    let run = |abort| {
        Command::new(std::env::current_exe().unwrap())
            .args(["--exact", "protocols::tests::spool_restart::filed_copy_survives_process_abort_and_imap_rename", "--nocapture"])
            .current_dir(root.path())
            .env(CHILD_ROOT, root.path())
            .env("MAILRS_KEVY_URL", "mem://filed-restart")
            .env("MAILRS_MAILDIR", &maildir)
            .env("MAILRS_TEST_ABORT", if abort { "1" } else { "0" })
            .status().unwrap()
    };
    assert_eq!(run(true).signal(), Some(6), "expected SIGABRT after filing");
    let original = maildir
        .join("golia.example.test/alice/.Receipts/new")
        .join(FILENAME);
    assert_eq!(std::fs::read(original).unwrap(), BODY);
    assert!(spool.join(FILENAME).is_file());
    assert!(root.path().join("spool/attempts").join(FILENAME).is_file());
    assert!(run(false).success());
    assert!(!spool.join(FILENAME).exists());
    assert!(!root.path().join("spool/attempts").join(FILENAME).exists());
}

async fn run_child(root: &Path) {
    let maildir = root.join("maildir");
    let data = root.join("kevy");
    std::fs::create_dir_all(&data).unwrap();
    let store =
        kevy_embedded::Store::open(kevy_embedded::Config::default().with_persist(&data)).unwrap();
    let state = FastcoreState::new(mailrs_mailbox_kevy::KevyMailboxStore::new(Arc::new(store)));
    let dir = directory(state, &maildir);
    let mut rules = kevy_client::Connection::connect("mem://filed-restart").unwrap();
    rules
        .set(
            mailrs_core_sidestate::sieve_key(USER).as_bytes(),
            br#"require "fileinto"; fileinto "Receipts";"#,
        )
        .unwrap();
    let drain = || {
        crate::spool_drain::drain_once(
            &root.join("spool/incoming/new"),
            maildir.to_str().unwrap(),
            &dir.state,
        )
    };
    if std::env::var("MAILRS_TEST_ABORT").unwrap() == "1" {
        drain();
        panic!("spool drain returned before aborting");
    }
    let mut client = Imap::connect(&dir).await;
    for cmd in [
        format!("LOGIN {USER} \"{PASSWORD}\""),
        "SELECT Receipts".into(),
        "STORE 1 +FLAGS (\\Seen)".into(),
        "RENAME Receipts Filed".into(),
        "CREATE Receipts".into(),
    ] {
        let reply = client.cmd(&cmd).await;
        assert!(tagged(&reply).contains(" OK "), "{cmd}: {reply}");
    }
    assert_eq!(drain().0, 1);
    assert!(client.cmd("SELECT Receipts").await.contains("* 0 EXISTS"));
    assert!(client.cmd("SELECT Filed").await.contains("* 1 EXISTS"));
    let fetch = client.cmd("FETCH 1 (FLAGS BODY.PEEK[TEXT])").await;
    assert!(
        fetch.contains("\\Seen") && fetch.contains("Order 37"),
        "{fetch}"
    );
}
