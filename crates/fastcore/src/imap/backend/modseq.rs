//! UID and MODSEQ bookkeeping.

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

use std::sync::Arc;

use crate::FastcoreState;

/// Kevy hash caching maildir base-filename → uid per user. The uid
/// values come from `allocate_uid` (keyed by Message-ID), i.e. the SAME
/// per-user uid space message wires and the web API use.
pub(crate) fn uid_cache_key(user: &str) -> String {
    mailrs_mailbox_kevy::keys::user_imap_file_uids(user)
}

/// Resolve the persistent uid for one maildir file, consulting /
/// filling the per-user cache. `seen` guards RFC 3501 uid uniqueness
/// within one mailbox scan: if two files claim the same uid (same
/// Message-ID copied twice into one folder), the second falls back to
/// a filename-keyed allocation.
pub(crate) fn resolve_uid(
    state: &Arc<FastcoreState>,
    user: &str,
    cache: &std::collections::HashMap<String, u32>,
    seen: &std::collections::HashSet<u32>,
    base: &str,
    path: &std::path::Path,
) -> u32 {
    if let Some(uid) = cache.get(base)
        && *uid != 0
        && !seen.contains(uid)
    {
        return *uid;
    }
    // miss (or intra-mailbox duplicate) — derive the allocation key
    let head = std::fs::read(path)
        .map(|b| b[..b.len().min(16 * 1024)].to_vec())
        .unwrap_or_default();
    let (message_id, ..) = crate::extract_headers(&head);
    let mut key = if message_id.is_empty() {
        format!("file:{base}")
    } else {
        message_id
    };
    let mut uid = state.mailbox.allocate_uid(user, &key).unwrap_or(0);
    if uid != 0 && seen.contains(&uid) {
        // duplicate Message-ID within this mailbox — force a distinct uid
        key = format!("file:{base}");
        uid = state.mailbox.allocate_uid(user, &key).unwrap_or(0);
    }
    if uid != 0 {
        let ck = uid_cache_key(user);
        let _ = state.mailbox.store_ref().hset(
            ck.as_bytes(),
            &[(base.as_bytes(), uid.to_string().as_bytes())],
        );
    }
    uid
}

pub(super) fn vanished_key(user: &str, folder: &str) -> String {
    format!("mailrs:user:{user}:imap:vanished:{folder}")
}

/// Read the persisted generation for SELECT or reserve the next generation
/// before publishing a newly created Maildir at a previously used name.
pub fn uidvalidity(
    state: &Arc<FastcoreState>,
    user: &str,
    mailbox_name: &str,
    creating: bool,
) -> std::io::Result<u32> {
    generation(state, user, mailbox_name, creating, 1)
}

pub(crate) fn generation(
    state: &Arc<FastcoreState>,
    user: &str,
    mailbox_name: &str,
    creating: bool,
    minimum: u32,
) -> std::io::Result<u32> {
    let key = format!("mailrs:user:{user}:imap:uidvalidity:{mailbox_name}");
    let now = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_secs() as u32)
        .unwrap_or(1)
        .max(1);
    state
        .mailbox
        .store_ref()
        .atomic(|ctx| {
            let mut next = now.max(minimum);
            if let Some(bytes) = ctx.get(key.as_bytes())? {
                let stored = std::str::from_utf8(&bytes)
                    .ok()
                    .and_then(|s| s.parse::<std::num::NonZeroU32>().ok())
                    .ok_or_else(|| {
                        std::io::Error::new(
                            std::io::ErrorKind::InvalidData,
                            "invalid stored IMAP UIDVALIDITY",
                        )
                    })?
                    .get();
                if !creating {
                    return Ok(stored);
                }
                next = next.max(
                    stored
                        .checked_add(1)
                        .ok_or_else(|| std::io::Error::other("IMAP UIDVALIDITY exhausted"))?,
                );
            }
            if creating {
                ctx.del(&[vanished_key(user, mailbox_name).as_bytes()]);
            }
            ctx.set(key.as_bytes(), next.to_string().as_bytes());
            Ok(next)
        })
        .map_err(std::io::Error::from)
}

/// Predicted next uid — the per-user allocation counter + 1. Strictly
/// greater than every uid in every mailbox (per-user uid space).
pub fn uid_next(state: &Arc<FastcoreState>, user: &str) -> u32 {
    let key = mailrs_mailbox_kevy::keys::user_next_uid(user);
    let last: u32 = state
        .mailbox
        .store_ref()
        .get(key.as_bytes())
        .ok()
        .flatten()
        .and_then(|v| String::from_utf8(v).ok())
        .and_then(|s| s.parse().ok())
        .unwrap_or(0);
    last.saturating_add(1)
}

/// Kevy hash caching maildir base-filename → modseq per user.
pub(crate) fn modseq_cache_key(user: &str) -> String {
    format!("mailrs:user:{user}:imap:modseq_by_file")
}

/// Bump and return the per-user modification sequence (RFC 7162).
/// Monotonic across every mailbox the user owns — a legal (if coarse)
/// HIGHESTMODSEQ domain.
pub fn bump_modseq(state: &Arc<FastcoreState>, user: &str) -> u64 {
    let key = format!("mailrs:user:{user}:imap:modseq");
    // +1 bias: never-mutated messages default to modseq 1, so the very
    // first bump must land at 2 — a raw first incr() returns 1 and the
    // mutation becomes invisible to CHANGEDSINCE
    state
        .mailbox
        .store_ref()
        .incr(key.as_bytes())
        .map(|v| (v.max(0) as u64) + 1)
        .unwrap_or(2)
}

/// Current highest modseq for the user (1 when never bumped).
pub fn highest_modseq(state: &Arc<FastcoreState>, user: &str) -> u64 {
    let key = format!("mailrs:user:{user}:imap:modseq");
    state
        .mailbox
        .store_ref()
        .get(key.as_bytes())
        .ok()
        .flatten()
        .and_then(|v| String::from_utf8(v).ok())
        .and_then(|s| s.parse::<u64>().ok())
        .map(|c| c + 1)
        .unwrap_or(1)
        .max(1)
}

/// Record a message file's modseq after a mutation.
pub fn set_file_modseq(state: &Arc<FastcoreState>, user: &str, base: &str, modseq: u64) {
    let ck = modseq_cache_key(user);
    let _ = state.mailbox.store_ref().hset(
        ck.as_bytes(),
        &[(base.as_bytes(), modseq.to_string().as_bytes())],
    );
}
