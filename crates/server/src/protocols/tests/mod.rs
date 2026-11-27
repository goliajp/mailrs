//! The two cores hold the same IMAP, POP3 and ManageSieve conversations.
//!
//! One scripted client talks to the shared sessions over fastcore's stores
//! and over the SQL store, from the same seed, and every reply is compared
//! with the one the script expects. Values each store mints on its own
//! (UIDVALIDITY, HIGHESTMODSEQ) are masked where they are read.
//!
//! One test, run in order: the POP3 and ManageSieve parts read what the
//! IMAP part left.

mod archive;
mod bodies;
mod checks;
mod expunged_sender;
mod folders;
mod forged_append;
mod harness;
mod held;
mod labelled;
mod limits;
mod moves;
mod passwordless;
mod script;
mod seen;
mod selection;
mod sent_append;
mod steps;
mod uidl;

use std::sync::Arc;
use std::time::Duration;

use mailrs_mail_protocols::backend::Directory;
use tokio::io::{AsyncBufReadExt, AsyncRead, AsyncWrite, AsyncWriteExt, BufReader};

/// What a client sends, and every line it expects back.
pub(super) struct Step {
    pub send: String,
    pub expect: String,
}

/// Mask the numbers each store chooses for itself: the digits after each
/// of these words, the uid APPENDUID gives, and COPYUID's destination
/// uids. The SQL store numbers a copy anew and the Maildir one keeps the
/// message's own uid; `checks` reads those back to see they are right.
fn masked(line: &str) -> String {
    let mut out = line.to_string();
    for (code, keep) in [("[APPENDUID ", 0), ("[COPYUID ", 1)] {
        if let Some(at) = out.find(code) {
            let start = at + code.len();
            let end = out[start..].find(']').map_or(out.len(), |n| start + n);
            let words: Vec<&str> = out[start..end].split(' ').collect();
            let mut shown = vec!["*"];
            shown.extend(words.iter().skip(1).take(keep));
            shown.extend(words.iter().skip(1 + keep).map(|_| "*"));
            out.replace_range(start..end, &shown.join(" "));
        }
    }
    for word in ["UIDVALIDITY ", "HIGHESTMODSEQ "] {
        let mut from = 0;
        while let Some(at) = out[from..].find(word) {
            let start = from + at + word.len();
            let digits = out[start..].bytes().take_while(u8::is_ascii_digit).count();
            out.replace_range(start..start + digits, "*");
            from = start;
        }
    }
    out
}

/// Run `steps` on one connection; each difference from the script, named
/// by the step that showed it.
async fn converse<S>(io: S, protocol: &str, steps: &[Step]) -> Vec<String>
where
    S: AsyncRead + AsyncWrite + Unpin,
{
    let (r, mut w) = tokio::io::split(io);
    let mut r = BufReader::new(r);
    let mut diffs = Vec::new();
    for step in steps {
        if !step.send.is_empty() {
            w.write_all(step.send.as_bytes()).await.unwrap();
        }
        let mut got = String::new();
        for _ in 0..step.expect.matches('\n').count() {
            let mut l = String::new();
            match tokio::time::timeout(Duration::from_secs(5), r.read_line(&mut l)).await {
                Ok(Ok(n)) if n > 0 => got.push_str(&masked(&l)),
                _ => {
                    got.push_str("<nothing more>\n");
                    break;
                }
            }
        }
        if got != step.expect {
            let sent = step.send.lines().next().unwrap_or("(connect)");
            diffs.push(format!(
                "{protocol} `{sent}`\n    expected: {:?}\n    got:      {got:?}",
                step.expect
            ));
        }
    }
    diffs
}

/// IMAP conversations on fresh connections, in order, after the first
/// four: each starts from what the one before left.
fn later() -> Vec<Vec<Step>> {
    vec![
        selection::unselect(),
        folders::status(),
        folders::fixed(),
        folders::resubscribe(),
        selection::close(),
        seen::seen(),
        moves::moves(),
    ]
}

async fn conversations<D: Directory>(
    dir: Arc<D>,
    home: std::path::PathBuf,
    net: &str,
) -> Vec<String> {
    let mut diffs = Vec::new();
    let (client, server) = tokio::io::duplex(1 << 20);
    tokio::spawn(mailrs_mail_protocols::imap::run(dir.clone(), server));
    diffs.extend(converse(client, "imap", &script::imap()).await);

    let (client, server) = tokio::io::duplex(1 << 20);
    tokio::spawn(mailrs_mail_protocols::imap::run(dir.clone(), server));
    diffs.extend(converse(client, "imap", &script::authenticate()).await);

    let (client, server) = tokio::io::duplex(1 << 20);
    let pop3 = mailrs_mail_protocols::pop3::session(dir.clone(), server, None);
    tokio::spawn(pop3);
    diffs.extend(converse(client, "pop3", &script::pop3()).await);

    let (client, server) = tokio::io::duplex(1 << 20);
    let sieve = mailrs_mail_protocols::managesieve::session(dir.clone(), server, None);
    tokio::spawn(sieve);
    diffs.extend(converse(client, "managesieve", &script::managesieve()).await);

    for steps in later() {
        let (client, server) = tokio::io::duplex(1 << 20);
        tokio::spawn(mailrs_mail_protocols::imap::run(dir.clone(), server));
        diffs.extend(converse(client, "imap", &steps).await);
    }
    diffs.extend(checks::uidplus(dir.clone()).await);
    diffs.extend(uidl::stable(dir.clone()).await);

    for steps in limits::imap() {
        let (client, server) = tokio::io::duplex(1 << 20);
        tokio::spawn(mailrs_mail_protocols::imap::run(dir.clone(), server));
        diffs.extend(converse(client, "imap", &steps).await);
    }
    for steps in limits::pop3() {
        let (client, server) = tokio::io::duplex(1 << 20);
        let pop3 = mailrs_mail_protocols::pop3::session(dir.clone(), server, None);
        tokio::spawn(pop3);
        diffs.extend(converse(client, "pop3", &steps).await);
    }
    diffs.extend(forged_append::append(dir.clone(), home.clone()).await);
    diffs.extend(sent_append::append_twice(dir.clone(), home.clone()).await);
    diffs.extend(bodies::folders(dir.clone(), home.clone(), net).await);
    diffs.extend(labelled::label(dir.clone(), home).await);
    folders::create(dir.clone()).await;
    folders::hierarchy(dir.clone()).await;
    diffs.extend(passwordless_refused(dir).await);
    diffs
}

/// No protocol signs into an account whose password is cleared, or whose
/// stored value is not a hash.
async fn passwordless_refused<D: Directory>(dir: Arc<D>) -> Vec<String> {
    let mut diffs = Vec::new();
    for steps in passwordless::imap() {
        let (client, server) = tokio::io::duplex(1 << 20);
        tokio::spawn(mailrs_mail_protocols::imap::run(dir.clone(), server));
        diffs.extend(converse(client, "imap", &steps).await);
    }
    for steps in passwordless::pop3() {
        let (client, server) = tokio::io::duplex(1 << 20);
        tokio::spawn(mailrs_mail_protocols::pop3::session(
            dir.clone(),
            server,
            None,
        ));
        diffs.extend(converse(client, "pop3", &steps).await);
    }
    for steps in passwordless::managesieve() {
        let (client, server) = tokio::io::duplex(1 << 20);
        tokio::spawn(mailrs_mail_protocols::managesieve::session(
            dir.clone(),
            server,
            None,
        ));
        diffs.extend(converse(client, "managesieve", &steps).await);
    }
    diffs
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn both_cores_hold_the_same_mail_conversations() {
    let backends = harness::start().await;
    let mut report = Vec::new();
    for diff in conversations(backends.fastcore.clone(), backends.home(0), harness::NET[0]).await {
        report.push(format!("fastcore: {diff}"));
    }
    for diff in conversations(backends.pg.clone(), backends.home(1), harness::NET[1]).await {
        report.push(format!("pg-core: {diff}"));
    }
    for name in ["Review", "All Mail"] {
        backends
            .fastcore_state
            .mailbox
            .create_label(harness::USER, name, "blue", 0)
            .unwrap();
        backends
            .pg
            .mailbox
            .create_label(harness::USER, name, "blue", 0)
            .await
            .unwrap();
    }
    let state = backends.fastcore_state.clone();
    let hold_fc = |tid: String| async move {
        state
            .mailbox
            .set_quarantined(harness::USER, &tid, true)
            .unwrap();
    };
    for diff in held::held(backends.fastcore.clone(), hold_fc).await {
        report.push(format!("fastcore: {diff}"));
    }
    let pg_store = backends.pg.mailbox.clone();
    let hold_pg = |tid: String| async move {
        pg_store
            .hold_thread(harness::USER, &tid, "ingest", "")
            .await
            .unwrap();
    };
    for diff in held::held(backends.pg.clone(), hold_pg).await {
        report.push(format!("pg-core: {diff}"));
    }
    report.extend(archived_alike(&backends).await);
    sent_append::submit_on_fastcore(&backends).await;
    for diff in sent_append::after_submission(backends.fastcore.clone(), backends.home(0)).await {
        report.push(format!("fastcore: {diff}"));
    }
    sent_append::submit_on_pg(&backends).await;
    for diff in sent_append::after_submission(backends.pg.clone(), backends.home(1)).await {
        report.push(format!("pg-core: {diff}"));
    }
    report.extend(expunged_alike(&backends).await);
    folders::read_renamed_tree(backends.pg.clone()).await;
    folders::delete_tree_member(backends.pg.clone()).await;
    folders::read_renamed_tree(backends.fastcore.clone()).await;
    assert!(
        report.is_empty(),
        "{} difference(s) from the script:\n\n{}",
        report.len(),
        report.join("\n\n")
    );
}

/// The expunge scenario on each core, reading the participant list the
/// conversation row shows.
async fn expunged_alike(backends: &harness::Backends) -> Vec<String> {
    let mut report = Vec::new();
    let state = backends.fastcore_state.clone();
    let listed = |tid: String| {
        let state = state.clone();
        async move {
            state
                .mailbox
                .get_thread_for_user(harness::USER, &tid)
                .unwrap()
                .map(|r| r.senders_csv)
                .unwrap_or_default()
        }
    };
    for diff in expunged_sender::expunged_sender(backends.fastcore.clone(), listed).await {
        report.push(format!("fastcore: {diff}"));
    }
    let pg_store = backends.pg.mailbox.clone();
    let listed = |tid: String| {
        let store = pg_store.clone();
        async move {
            let ids = [tid];
            let q = mailrs_mailbox::pg::ThreadQuery {
                archived: None,
                trashed: None,
                thread_ids: Some(&ids),
                ..mailrs_mailbox::pg::ThreadQuery::all(harness::USER)
            };
            store
                .thread_rows(&q)
                .await
                .unwrap()
                .first()
                .map(|r| r.participants.clone())
                .unwrap_or_default()
        }
    };
    for diff in expunged_sender::expunged_sender(backends.pg.clone(), listed).await {
        report.push(format!("pg-core: {diff}"));
    }
    report
}

/// The archive script on each core, archiving and reading back the archive
/// the way each core's web does.
async fn archived_alike(backends: &harness::Backends) -> Vec<String> {
    let mut report = Vec::new();
    let state = backends.fastcore_state.clone();
    let on_web = |tid: String| async move {
        state
            .mailbox
            .set_archived(harness::USER, &tid, true)
            .unwrap();
    };
    let state = backends.fastcore_state.clone();
    let archived = |tid: String| {
        let state = state.clone();
        async move {
            state
                .mailbox
                .get_thread_for_user(harness::USER, &tid)
                .unwrap()
                .is_some_and(|r| r.archived)
        }
    };
    for diff in archive::archive(backends.fastcore.clone(), on_web, archived).await {
        report.push(format!("fastcore: {diff}"));
    }
    let pg_store = backends.pg.mailbox.clone();
    let on_web = |tid: String| async move {
        pg_store.archive_thread(harness::USER, &tid).await.unwrap();
    };
    let pg_store = backends.pg.mailbox.clone();
    let archived = |tid: String| {
        let store = pg_store.clone();
        async move {
            let ids = [tid];
            let q = mailrs_mailbox::pg::ThreadQuery {
                archived: None,
                thread_ids: Some(&ids),
                ..mailrs_mailbox::pg::ThreadQuery::all(harness::USER)
            };
            store
                .thread_rows(&q)
                .await
                .unwrap()
                .first()
                .is_some_and(|r| r.archived)
        }
    };
    for diff in archive::archive(backends.pg.clone(), on_web, archived).await {
        report.push(format!("pg-core: {diff}"));
    }
    report
}

#[test]
fn the_minted_numbers_are_masked_and_nothing_else() {
    assert_eq!(
        masked("* OK [UIDVALIDITY 1760000000] Version 1\r\n"),
        "* OK [UIDVALIDITY *] Version 1\r\n"
    );
    assert_eq!(
        masked("* OK [UIDNEXT 4] Predicted next UID\r\n"),
        "* OK [UIDNEXT 4] Predicted next UID\r\n"
    );
    assert_eq!(
        masked("* STATUS INBOX (UIDVALIDITY 17 UIDNEXT 4 HIGHESTMODSEQ 9)\r\n"),
        "* STATUS INBOX (UIDVALIDITY * UIDNEXT 4 HIGHESTMODSEQ *)\r\n"
    );
    assert_eq!(
        masked("a1 OK [APPENDUID 1760000000 9] APPEND completed\r\n"),
        "a1 OK [APPENDUID * *] APPEND completed\r\n"
    );
    assert_eq!(
        masked("* OK [COPYUID 1760000000 4,5 11,12] Moved\r\n"),
        "* OK [COPYUID * 4,5 *] Moved\r\n"
    );
}
