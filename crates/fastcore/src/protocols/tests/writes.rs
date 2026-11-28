//! A write the Maildir refused is answered NO, not reported as done.

use super::{Imap, PASSWORD, USER, directory, inbox, state, tagged};

async fn selected(root: &std::path::Path) -> Imap {
    let mut c = Imap::connect(&directory(state(), root)).await;
    c.cmd(&format!("LOGIN {USER} \"{PASSWORD}\"")).await;
    let r = c.cmd("SELECT INBOX").await;
    assert!(tagged(&r).contains("OK [READ-WRITE]"), "{r}");
    c
}

#[tokio::test]
async fn a_store_whose_file_is_gone_is_refused() {
    let tmp = tempfile::tempdir().unwrap();
    let dir = inbox(tmp.path(), &["new/1700000001.M1P1.h"]);
    let mut c = selected(tmp.path()).await;
    std::fs::remove_file(dir.join("new/1700000001.M1P1.h")).unwrap();

    let r = c.cmd("STORE 1 +FLAGS (\\Seen)").await;

    assert!(tagged(&r).starts_with("a3 NO STORE failed"), "{r}");
    assert!(!r.contains("FETCH"), "{r}");
}

#[tokio::test]
async fn an_expunge_that_cannot_delete_is_refused_and_not_announced() {
    let tmp = tempfile::tempdir().unwrap();
    let dir = inbox(
        tmp.path(),
        &["cur/1700000001.M1P1.h:2,T", "cur/1700000002.M2P1.h:2,T"],
    );
    let mut c = selected(tmp.path()).await;
    // a directory in the file's place: unlink fails, for root as well
    let stuck = dir.join("cur/1700000002.M2P1.h:2,T");
    std::fs::remove_file(&stuck).unwrap();
    std::fs::create_dir(&stuck).unwrap();

    let r = c.cmd("EXPUNGE").await;

    // highest seqno first: the stuck one is tried first and stops the rest
    assert!(r.starts_with("a3 NO EXPUNGE failed"), "{r}");
    assert!(dir.join("cur/1700000001.M1P1.h:2,T").exists());
}

#[tokio::test]
async fn an_expunge_of_a_file_already_gone_is_announced() {
    let tmp = tempfile::tempdir().unwrap();
    let dir = inbox(tmp.path(), &["cur/1700000001.M1P1.h:2,T"]);
    let mut c = selected(tmp.path()).await;
    std::fs::remove_file(dir.join("cur/1700000001.M1P1.h:2,T")).unwrap();

    let r = c.cmd("EXPUNGE").await;

    assert_eq!(r, "* 1 EXPUNGE\r\na3 OK EXPUNGE completed\r\n");
}

#[tokio::test]
async fn an_expunge_cannot_announce_mail_hidden_by_an_outage_or_flag_change() {
    let tmp = tempfile::tempdir().unwrap();
    let name = "1700000001.M1P1.h";
    let dir = inbox(tmp.path(), &[&format!("cur/{name}:2,T")]);
    let mut c = selected(tmp.path()).await;
    let detached = tmp.path().join("detached");
    std::fs::rename(dir.join("cur"), &detached).unwrap();
    let r = c.cmd("EXPUNGE").await;
    assert!(tagged(&r).contains(" NO "), "{r}");
    assert!(!r.contains("* 1 EXPUNGE"), "{r}");

    std::fs::rename(&detached, dir.join("cur")).unwrap();
    let original = dir.join(format!("cur/{name}:2,T"));
    let changed = dir.join(format!("cur/{name}:2,S"));
    std::fs::rename(&original, &changed).unwrap();
    let r = c.cmd("EXPUNGE").await;
    assert!(tagged(&r).contains(" NO "), "{r}");
    assert!(!r.contains("* 1 EXPUNGE"), "{r}");
    assert!(changed.is_file());
    let r = c.cmd("SELECT INBOX").await;
    assert!(r.contains("* 1 EXISTS"), "{r}");
}

#[tokio::test]
async fn two_sessions_confirming_one_expunge_leave_one_deletion_in_the_audit_log() {
    use mailrs_core_sidestate::families::audit::{AuditFact, DELETED_FOREVER};
    use mailrs_core_sidestate::keys::admin::AUDIT_LOG;
    let tmp = tempfile::tempdir().unwrap();
    let home = inbox(tmp.path(), &["cur/1700000001.M1P1.h:2,T"]);
    let mut state = state();
    let url = "mem://imap-two-sessions-expunge-audit";
    let mut audit = kevy_client::Connection::connect(url).unwrap();
    state.net_url = Some(url.into());
    let dir = directory(state, tmp.path());
    let mut first = Imap::connect(&dir).await;
    let mut second = Imap::connect(&dir).await;
    for client in [&mut first, &mut second] {
        client.cmd(&format!("LOGIN {USER} \"{PASSWORD}\"")).await;
        let response = client.cmd("SELECT INBOX").await;
        assert!(response.contains("* 1 EXISTS"), "{response}");
    }
    for client in [&mut first, &mut second] {
        let response = client.cmd("EXPUNGE").await;
        assert!(response.contains("* 1 EXPUNGE"), "{response}");
        assert!(tagged(&response).contains("OK EXPUNGE"), "{response}");
    }
    assert!(!home.join("cur/1700000001.M1P1.h:2,T").exists());
    let rows = audit.lrange(AUDIT_LOG, 0, -1).unwrap();
    let deletes: Vec<_> = rows
        .iter()
        .map(|r| serde_json::from_slice::<AuditFact>(r).unwrap())
        .filter(|row| row.action == DELETED_FOREVER)
        .collect();
    assert_eq!(deletes.len(), 1);
    assert_eq!(deletes[0].actor, USER);
    assert_eq!(
        deletes[0].detail,
        "messages=1 via=imap credential=password_or_app_password"
    );
}
