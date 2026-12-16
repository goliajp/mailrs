//! Message rows whose maildir file cannot be read: the walk over every
//! reader's messages, and what to say about one whose file is not there.
//! The payment-account backfill lists them on request; the weekly check
//! ([`weekly`]) records them and hands them to the ops daemon.

mod weekly;

#[cfg(test)]
mod tests;

pub(crate) use weekly::{check_now_route, spawn, status};

use std::time::Duration;

use mailrs_core_api::method::message::MessageWire;

use super::thread_cursor::{After, threads_after, users_from};
use crate::FastcoreState;

/// Messages between pauses.
pub(crate) const PAUSE_EVERY: u64 = 200;

/// Where a walk ended.
pub(crate) struct Walked {
    pub walked: u64,
    /// Stopped by `go_on` before the last thread.
    pub stopped_early: bool,
    /// The last thread finished.
    pub last: Option<After>,
}

/// Every message of every user in `users`, in (user, thread) order from
/// `after` on, pausing `pause` every [`PAUSE_EVERY`] messages. `go_on` is
/// asked with the count so far before each thread; `each` gets
/// `(user, thread, message)`.
pub(crate) fn walk(
    state: &FastcoreState,
    users: Vec<String>,
    after: Option<&After>,
    pause: Duration,
    mut go_on: impl FnMut(u64) -> bool,
    mut each: impl FnMut(&str, &str, &str) -> std::io::Result<()>,
) -> std::io::Result<Walked> {
    let mut w = Walked {
        walked: 0,
        stopped_early: false,
        last: None,
    };
    'walk: for user in &users_from(users, after) {
        for tid in threads_after(state, user, after) {
            if !go_on(w.walked) {
                w.stopped_early = true;
                break 'walk;
            }
            for mid in state
                .mailbox
                .user_thread_message_ids(user, &tid)
                .unwrap_or_default()
            {
                w.walked += 1;
                if w.walked.is_multiple_of(PAUSE_EVERY) {
                    std::thread::sleep(pause);
                }
                each(user, &tid, &mid)?;
            }
            w.last = Some(After {
                user: user.clone(),
                thread: tid.clone(),
            });
        }
    }
    Ok(w)
}

/// One message whose file was not read, and which step failed. Names and
/// times only: no subject, sender or body.
pub(crate) struct Missing {
    pub user: String,
    pub thread: String,
    pub message: String,
    pub reason: &'static str,
    pub wire: Option<MessageWire>,
}

impl Missing {
    pub(crate) fn to_json(&self) -> serde_json::Value {
        let mut v = serde_json::json!({
            "user": self.user,
            "thread": self.thread,
            "message": self.message,
            "reason": self.reason,
        });
        if let Some(w) = &self.wire {
            v["blob_ref"] = w.blob_ref.to_string().into();
            v["internal_date"] = w.internal_date.into();
            v["date"] = w.date.into();
            v["size"] = w.size.into();
            v["mailbox_id"] = w.mailbox_id.to_string().into();
        }
        v
    }
}

/// The message's own row, or why it could not be had.
fn row(state: &FastcoreState, user: &str, mid: &str) -> Result<MessageWire, &'static str> {
    let view = match state.mailbox.user_message_view(user, mid) {
        Ok(Some(view)) => view,
        Ok(None) => return Err("no message view"),
        Err(_) => return Err("message view unreadable"),
    };
    serde_json::from_slice::<MessageWire>(&view).map_err(|_| "message view does not decode")
}

/// Why a message whose file was not read was not, without reading it
/// again.
pub(crate) fn why_missing(state: &FastcoreState, user: &str, tid: &str, mid: &str) -> Missing {
    let (reason, wire) = match row(state, user, mid) {
        Err(reason) => (reason, None),
        Ok(w) if w.blob_ref.is_empty() => ("no blob_ref", Some(w)),
        Ok(w) => ("maildir file not read", Some(w)),
    };
    Missing {
        user: user.to_string(),
        thread: tid.to_string(),
        message: mid.to_string(),
        reason,
        wire,
    }
}

/// Read the message's file: `None` when it reads. An error is a mailbox
/// directory that cannot be looked in, which says nothing about the file.
pub(crate) fn look(
    state: &FastcoreState,
    user: &str,
    tid: &str,
    mid: &str,
) -> std::io::Result<Option<Missing>> {
    let blob_ref = match row(state, user, mid) {
        Ok(w) if !w.blob_ref.is_empty() => w.blob_ref.to_string(),
        _ => return Ok(Some(why_missing(state, user, tid, mid))),
    };
    let read = crate::maildir_scan::try_read_maildir_file_in(&state.maildir_root, user, &blob_ref)?;
    Ok(match read {
        Some(_) => None,
        None => Some(why_missing(state, user, tid, mid)),
    })
}
