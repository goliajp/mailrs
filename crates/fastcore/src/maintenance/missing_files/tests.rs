use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::Duration;

use super::weekly::{CheckCounts, pass};
use crate::FastcoreState;
use crate::maintenance::hangup::seed;

const USER: &str = "u@x";

/// Two one-message conversations of `u@x` whose rows name the file
/// `missing-file`, with the mailbox's new/ and cur/ in place and no file.
fn fixture() -> (tempfile::TempDir, Arc<FastcoreState>) {
    let root = tempfile::tempdir().unwrap();
    for sub in ["new", "cur"] {
        std::fs::create_dir_all(root.path().join("x/u").join(sub)).unwrap();
    }
    let store =
        kevy_embedded::Store::open(kevy_embedded::Config::default().with_feed(1 << 20)).unwrap();
    let mut state = FastcoreState::new(mailrs_mailbox_kevy::KevyMailboxStore::new(Arc::new(store)));
    state.maildir_root = root.path().to_str().unwrap().into();
    let state = Arc::new(state);
    seed(&state, USER, 2);
    (root, state)
}

fn file(root: &Path) -> PathBuf {
    root.join("x/u/new/missing-file")
}

fn counts(walked: u64, recorded: u64, new: u64, dropped: u64) -> CheckCounts {
    CheckCounts {
        walked,
        recorded,
        new,
        dropped,
    }
}

#[test]
fn a_missing_file_is_recorded_once_with_when_it_was_first_seen() {
    let (_root, state) = fixture();
    assert_eq!(super::status(&state), None, "no check has run");
    assert_eq!(
        pass(&state, 1000, Duration::ZERO).unwrap(),
        counts(2, 2, 2, 0)
    );
    let s = super::status(&state).unwrap();
    assert_eq!((s.checked_at, s.total), (1000, 2));
    let messages: Vec<_> = s.records.iter().map(|r| r.message.as_str()).collect();
    assert_eq!(messages, ["m0@x", "m1@x"]);
    for r in &s.records {
        assert_eq!(r.user, USER);
        assert_eq!(r.reason, "maildir file not read");
        assert_eq!(r.blob_ref.as_deref(), Some("missing-file"));
        assert_eq!(r.first_seen, 1000);
    }

    // the next week: the same two, nothing new, still first seen at 1000
    assert_eq!(
        pass(&state, 2000, Duration::ZERO).unwrap(),
        counts(2, 2, 0, 0)
    );
    let again = super::status(&state).unwrap();
    assert_eq!(again.checked_at, 2000);
    assert_eq!(again.records, s.records);
}

#[test]
fn a_record_whose_file_reads_again_is_dropped() {
    let (root, state) = fixture();
    pass(&state, 1000, Duration::ZERO).unwrap();
    std::fs::write(file(root.path()), b"Subject: back\r\n\r\nbody\r\n").unwrap();
    assert_eq!(
        pass(&state, 2000, Duration::ZERO).unwrap(),
        counts(2, 0, 0, 2)
    );
    let s = super::status(&state).unwrap();
    assert_eq!((s.checked_at, s.total), (2000, 0));
    assert!(s.records.is_empty());
}

#[test]
fn a_file_that_reads_is_never_recorded() {
    let (root, state) = fixture();
    std::fs::write(file(root.path()), b"Subject: here\r\n\r\nbody\r\n").unwrap();
    assert_eq!(
        pass(&state, 1000, Duration::ZERO).unwrap(),
        counts(2, 0, 0, 0)
    );
    assert_eq!(super::status(&state).unwrap().total, 0);
}

/// A mailbox directory that cannot be looked in is not 48,700 missing
/// files: the check stops and records nothing.
#[test]
fn a_maildir_that_cannot_be_read_records_nothing() {
    let (root, state) = fixture();
    std::fs::remove_dir_all(root.path().join("x")).unwrap();
    assert!(pass(&state, 1000, Duration::ZERO).is_err());
    assert_eq!(super::status(&state), None);
    assert!(state.mailbox.missing_files().unwrap().is_empty());
}

/// Every file under `root`, with its bytes.
fn files(root: &Path) -> Vec<(PathBuf, Vec<u8>)> {
    let mut out = Vec::new();
    let mut dirs = vec![root.to_path_buf()];
    while let Some(dir) = dirs.pop() {
        for e in std::fs::read_dir(&dir).unwrap() {
            let p = e.unwrap().path();
            match p.is_dir() {
                true => dirs.push(p),
                false => out.push((p.clone(), std::fs::read(&p).unwrap())),
            }
        }
    }
    out.sort();
    out
}

/// The keys every store write after `at` touched.
fn written_keys(state: &FastcoreState, at: kevy_embedded::FeedPosition) -> Vec<String> {
    let batch = state
        .mailbox
        .store_ref()
        .changes_since(at, 10_000, &[])
        .unwrap();
    batch
        .changes
        .iter()
        .filter_map(|c| c.argv.get(1))
        .map(|k| String::from_utf8_lossy(k).into_owned())
        .collect()
}

#[test]
fn the_check_writes_only_its_own_records_and_touches_no_file() {
    let (root, state) = fixture();
    // present, then gone, then back: a record written, kept, dropped
    std::fs::write(file(root.path()), b"Subject: here\r\n\r\nbody\r\n").unwrap();
    let before_files = files(root.path());
    let at = state.mailbox.store_ref().changes_tail().unwrap();
    pass(&state, 1000, Duration::ZERO).unwrap();
    std::fs::remove_file(file(root.path())).unwrap();
    let gone = files(root.path());
    pass(&state, 2000, Duration::ZERO).unwrap();
    assert_eq!(files(root.path()), gone, "the check moved or wrote a file");
    std::fs::write(file(root.path()), b"Subject: here\r\n\r\nbody\r\n").unwrap();
    pass(&state, 3000, Duration::ZERO).unwrap();
    assert_eq!(files(root.path()), before_files);
    let keys = written_keys(&state, at);
    assert!(
        !keys.is_empty(),
        "the feed saw none of the check's own writes"
    );
    for k in &keys {
        assert!(
            k.starts_with("mailrs:missingfiles"),
            "the check wrote {k}: {keys:?}"
        );
    }
}
