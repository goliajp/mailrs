//! Kevy + maildir backend for the fastcore IMAP server.
//!
//! Responsibilities:
//! - Verify LOGIN credentials against fastcore's embedded kevy account
//!   store (same hash format webapi uses).
//! - Enumerate a user's mailboxes from their maildir directory (INBOX
//!   plus every Maildir++ subfolder).
//! - Enumerate + fetch messages inside a mailbox.
//! - Persist per-message flag updates via Maildir++ filename info
//!   (`:2,SRF` etc — the storage-maildir crate handles the rename).

use std::path::PathBuf;
use std::sync::Arc;

use mailrs_maildir::{Flag, Maildir};

use crate::FastcoreState;

pub(crate) mod catalog;
mod flags;
mod modseq;

pub(crate) use flags::*;
pub(crate) use modseq::*;

/// A logical IMAP mailbox — a user's INBOX or Maildir++ subfolder.
#[derive(Debug, Clone)]
pub struct MailboxInfo {
    /// IMAP mailbox name (`INBOX`, `Sent`, `Drafts`, etc — no leading dot).
    pub name: String,
    /// UIDVALIDITY captured when a protocol session resolved a personal mailbox.
    pub(crate) selected_generation: Option<u32>,
    /// Original key for the folder’s UIDVALIDITY and vanished history.
    pub state_name: String,
    /// Absolute disk path to the Maildir root for this mailbox.
    pub path: PathBuf,
}

/// A message row served to the IMAP session.
#[derive(Debug, Clone)]
pub struct ImapMessage {
    /// Persistent UID from the per-user allocator (same uid space the
    /// web API / message wires use — keyed by Message-ID, cached per
    /// maildir filename in kevy). Stable across sessions and restarts;
    /// never reused after expunge (the allocator is monotonic).
    pub uid: u32,
    /// Sequence number (1-based) in the current mailbox view. Follows
    /// same session-lifetime rules as `uid`.
    pub seqno: u32,
    /// Absolute path to the Maildir file (cur/ or new/).
    pub path: PathBuf,
    /// Flags derived from the Maildir filename info section.
    pub flags: Vec<Flag>,
    /// Timestamp component of the Maildir filename (unix seconds).
    /// Used for INTERNALDATE. Falls back to file mtime.
    pub internal_date: i64,
    /// File size in bytes.
    pub size: u64,
    /// CONDSTORE modification sequence (RFC 7162). 1 for messages that
    /// were never flag-mutated since tracking began.
    pub modseq: u64,
}

/// Verify a password against the hash stored in the account blob, by the one
/// sign-in check. Returns `false` on any parse / IO failure — never leaks the
/// reason.
pub fn verify_password(state: &FastcoreState, user: &str, password: &str) -> bool {
    let Ok(Some(blob)) = state.mailbox.get_account_blob(user) else {
        // no account: the same argon2 work, so timing does not tell
        mailrs_core::users::dummy_verify(password);
        return false;
    };
    let Ok(v) = serde_json::from_str::<serde_json::Value>(&blob) else {
        return false;
    };
    let Some(hash_str) = v.get("password_hash").and_then(|h| h.as_str()) else {
        return false;
    };
    mailrs_auth_guard::password::matches(password, hash_str)
}

/// Discover every mailbox a user owns: INBOX plus every Maildir++
/// subfolder (`.<name>/`). Order is deterministic — INBOX first, then
/// alphabetical.
pub fn list_mailboxes(state: &Arc<FastcoreState>, user: &str) -> Vec<MailboxInfo> {
    let _ = state; // account existence is verified at LOGIN time
    list_mailboxes_in(&maildir_root(), user)
}

/// `MAILRS_MAILDIR`, the directory holding every user's maildir.
pub fn maildir_root() -> PathBuf {
    PathBuf::from(std::env::var("MAILRS_MAILDIR").unwrap_or_else(|_| "/data/maildir".into()))
}

/// [`list_mailboxes`] under `root` rather than `MAILRS_MAILDIR`.
pub fn list_mailboxes_in(root: &std::path::Path, user: &str) -> Vec<MailboxInfo> {
    discover_mailboxes(root, user, || Ok(true), |_| Ok(())).expect("directory errors are ignored")
}

pub(crate) fn try_list_mailboxes_in(
    root: &std::path::Path,
    user: &str,
) -> std::io::Result<Vec<MailboxInfo>> {
    discover_mailboxes(root, user, || Ok(true), Err)
}

pub(crate) fn standard_folder_marker(user: &str) -> String {
    format!("mailrs:user:{user}:imap:standard_folders")
}

pub(crate) fn has_maildir_history(state: &FastcoreState, user: &str) -> std::io::Result<bool> {
    let store = state.mailbox.store_ref();
    for key in [
        standard_folder_marker(user),
        mailrs_mailbox_kevy::keys::user_next_uid(user),
    ] {
        if store
            .get(key.as_bytes())
            .map_err(std::io::Error::other)?
            .is_some()
        {
            return Ok(true);
        }
    }
    Ok(false)
}

pub(crate) fn account_mailboxes(
    state: &FastcoreState,
    root: &std::path::Path,
    user: &str,
    include_unprovisioned_inbox: bool,
) -> std::io::Result<Vec<MailboxInfo>> {
    if mailrs_intake::maildir::mailbox_dir("", user).is_none() {
        return Err(std::io::Error::other("invalid mailbox address"));
    }
    discover_mailboxes(
        root,
        user,
        || {
            if has_maildir_history(state, user)? {
                return Err(std::io::Error::new(
                    std::io::ErrorKind::NotFound,
                    "established account Maildir unavailable",
                ));
            }
            Ok(include_unprovisioned_inbox)
        },
        Err,
    )
}

fn discover_mailboxes(
    root: &std::path::Path,
    user: &str,
    include_missing_inbox: impl FnOnce() -> std::io::Result<bool>,
    on_error: impl Fn(std::io::Error) -> std::io::Result<()>,
) -> std::io::Result<Vec<MailboxInfo>> {
    let Some((local, domain)) = user.split_once('@') else {
        return Ok(Vec::new());
    };
    let base = root.join(domain).join(local);
    let mut out = vec![MailboxInfo {
        name: "INBOX".into(),
        selected_generation: None,
        state_name: "INBOX".into(),
        path: base.clone(),
    }];
    let mut catalog = match catalog::Catalog::load(&base) {
        Ok(catalog) => catalog,
        Err(error) => {
            on_error(error)?;
            return Ok(out);
        }
    };
    let iter = match std::fs::read_dir(&base) {
        Ok(iter) => iter,
        Err(e) => {
            if e.kind() == std::io::ErrorKind::NotFound {
                if !include_missing_inbox()? {
                    out.clear();
                }
                // An account without deliveries may lack its own directory.
                // Its configured storage root must still be reachable.
                if let Err(error) = std::fs::read_dir(root) {
                    on_error(error)?;
                }
            } else {
                on_error(e)?;
            }
            return Ok(out);
        }
    };
    let mut subs: Vec<MailboxInfo> = Vec::new();
    for entry in iter {
        let (ft, entry) = match entry.and_then(|entry| Ok((entry.file_type()?, entry))) {
            Ok(pair) => pair,
            Err(e) => {
                on_error(e)?;
                continue;
            }
        };
        if !ft.is_dir() {
            continue;
        }
        let name = entry.file_name().to_string_lossy().into_owned();
        if catalog
            .deleting
            .as_ref()
            .is_some_and(|d| d.component == name)
        {
            continue;
        }
        if !name.starts_with('.') || name == "." || name == ".." {
            continue;
        }
        // Maildir++ hides "reserved" dirs — cur / new / tmp
        // themselves are never subfolders because they're not
        // dot-prefixed. `..` / `.` filtered above. Anything else that
        // has its own {cur,new,tmp} triplet counts as a mailbox.
        let sub_path = base.join(&name);
        if let Err(error) = std::fs::read_dir(sub_path.join("new")) {
            use std::io::ErrorKind::{NotADirectory, NotFound};
            if matches!(error.kind(), NotFound | NotADirectory) {
                // A marked hierarchy entry remains part of its parent's tree
                // while its delivery directory is offline.
                match mailrs_intake::maildir::hierarchy_name(&sub_path) {
                    Ok(Some(_)) => on_error(error)?,
                    Ok(None) => {}
                    Err(marker_error) => on_error(marker_error)?,
                }
            } else {
                on_error(error)?;
            }
            continue;
        }
        // IMAP name = subfolder without leading dot; nested dots
        // preserved so `.Work.Client` shows as `Work.Client`.
        if let Some(entry) = catalog.folders.remove(&name) {
            subs.push(MailboxInfo {
                name: entry.name,
                selected_generation: None,
                state_name: entry.state_name,
                path: sub_path,
            });
            continue;
        }
        if name.starts_with("..mailrs-h-id-imap-create-") {
            match sub_path.join(catalog::MAPPED_MARKER).try_exists() {
                Ok(true) => continue,
                Ok(false) => {}
                Err(error) => {
                    on_error(error)?;
                    continue;
                }
            }
        }
        let imap_name = match mailrs_intake::maildir::hierarchy_name(&sub_path) {
            Ok(Some(logical)) => logical,
            Ok(None) => name.trim_start_matches('.').to_string(),
            Err(e) => {
                on_error(e)?;
                continue;
            }
        };
        subs.push(MailboxInfo {
            selected_generation: None,
            state_name: imap_name.clone(),
            name: imap_name,
            path: sub_path,
        });
    }
    if !catalog.folders.is_empty() {
        on_error(std::io::Error::other(
            "mailbox directory missing from folder catalog scan",
        ))?;
    }
    subs.sort_by(|a, b| a.name.cmp(&b.name));
    out.extend(subs);
    Ok(out)
}

/// A client syncing a mailbox must see both Maildir directories or a failure.
pub(crate) fn try_list_messages(
    state: &Arc<FastcoreState>,
    user: &str,
    mb: &MailboxInfo,
) -> std::io::Result<Vec<ImapMessage>> {
    let dir = Maildir::open(&mb.path);
    let mut entries = dir.scan_new()?;
    entries.extend(dir.scan_cur()?);
    entries.sort_by(|a, b| a.id.0.cmp(&b.id.0));

    let mck = modseq_cache_key(user);
    let modseqs: std::collections::HashMap<String, u64> = state
        .mailbox
        .store_ref()
        .hgetall(mck.as_bytes())
        .unwrap_or_default()
        .into_iter()
        .filter_map(|(k, v)| {
            Some((
                String::from_utf8(k).ok()?,
                std::str::from_utf8(&v).ok()?.parse().ok()?,
            ))
        })
        .collect();

    // one HGETALL up front — subsequent SELECTs are cache hits only
    let ck = uid_cache_key(user);
    let cache: std::collections::HashMap<String, u32> = state
        .mailbox
        .store_ref()
        .hgetall(ck.as_bytes())
        .unwrap_or_default()
        .into_iter()
        .filter_map(|(k, v)| {
            Some((
                String::from_utf8(k).ok()?,
                std::str::from_utf8(&v).ok()?.parse().ok()?,
            ))
        })
        .collect();

    let mut seen: std::collections::HashSet<u32> = std::collections::HashSet::new();
    let mut out = Vec::with_capacity(entries.len());
    for e in entries {
        let modseq = modseqs.get(&e.id.0).copied().unwrap_or(1);
        let uid = resolve_uid(state, user, &cache, &seen, &e.id.0, &e.path);
        if uid != 0 {
            seen.insert(uid);
        }
        let size = std::fs::metadata(&e.path).map(|m| m.len()).unwrap_or(0);
        let (seconds, suffix) = e.id.0.split_once('.').unwrap_or((&e.id.0, ""));
        // Dated imports explicitly encode their timestamp, including dates
        // before 2000. Keep the existing mtime fallback for legacy filenames.
        let internal_date = seconds
            .parse::<i64>()
            .ok()
            .filter(|epoch| *epoch > 946_684_800 || suffix.starts_with('I'))
            .or_else(|| {
                std::fs::metadata(&e.path)
                    .and_then(|m| m.modified())
                    .ok()
                    .and_then(|t| t.duration_since(std::time::UNIX_EPOCH).ok())
                    .map(|d| d.as_secs() as i64)
            })
            .unwrap_or(0);
        out.push(ImapMessage {
            uid,
            seqno: 0, // assigned after the uid sort below
            path: e.path,
            flags: e.flags,
            internal_date,
            size,
            modseq,
        });
    }
    // RFC 3501: uids must be ascending with sequence order
    out.sort_by_key(|m| m.uid);
    for (idx, m) in out.iter_mut().enumerate() {
        m.seqno = (idx + 1) as u32;
    }
    Ok(out)
}

/// Read the raw bytes of a message. Returns `None` when the file is
/// gone (expunged / moved / deleted since the scan).
pub fn read_message(msg: &ImapMessage) -> Option<Vec<u8>> {
    std::fs::read(&msg.path).ok()
}
