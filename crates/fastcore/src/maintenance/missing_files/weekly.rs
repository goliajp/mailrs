//! The weekly check: walk every message, record each one whose file
//! cannot be read the first time it is found, drop the record once its
//! file reads again or the message is gone, and answer what is recorded
//! on `/v1/ops/status` for the ops daemon to alert on.
//!
//! It only reads mail: no message row, flag or file is written, moved or
//! deleted. Its own writes are the records and the time of the last check.
//!
//! The walk cannot be made incremental: a file can go without any write
//! mailrs sees (a disk fault, a restore, a hand edit), so there is no
//! change to follow. A check reads every message row and its file once,
//! about 48,700 on prod at the end of 2026, pausing every
//! [`PAUSE_EVERY`](super::PAUSE_EVERY) messages; it runs once a week, and
//! writes only for a message found for the first time or no longer
//! missing. The time of the last check is kept, so a restart does not
//! start the walk again.

use std::collections::{HashMap, HashSet};
use std::sync::Arc;
use std::time::Duration;

use mailrs_core_api::method::ops::{MAX_MISSING_FILE_RECORDS, MissingFileWire, MissingFilesWire};
use mailrs_mailbox_kevy::keys;

use super::{look, walk};
use crate::FastcoreState;

const WEEK: i64 = 7 * 86_400;
/// After a start, before a check that is due.
const AFTER_START: Duration = Duration::from_secs(10 * 60);
/// Pause every [`PAUSE_EVERY`](super::PAUSE_EVERY) messages.
const PAUSE: Duration = Duration::from_millis(100);

/// One recorded message, as stored. The stored record also carries the
/// row's dates, size and mailbox.
#[derive(serde::Deserialize)]
struct Record {
    user: String,
    thread: String,
    message: String,
    reason: String,
    blob_ref: Option<String>,
    first_seen: i64,
}

#[derive(serde::Serialize, serde::Deserialize)]
struct Check {
    finished_at: i64,
    walked: u64,
    recorded: u64,
    new: u64,
    dropped: u64,
}

fn now() -> i64 {
    chrono::Utc::now().timestamp()
}

/// Start the weekly check on the background maintenance runtime.
pub(crate) fn spawn(state: Arc<FastcoreState>) {
    crate::maintenance::offload::spawn(async move {
        let mut wait = first_wait(&state, now());
        loop {
            tokio::time::sleep(wait).await;
            let st = state.clone();
            let started = now();
            match tokio::task::spawn_blocking(move || pass(&st, started, PAUSE)).await {
                Ok(Ok(c)) => tracing::info!(
                    walked = c.walked,
                    recorded = c.recorded,
                    new = c.new,
                    dropped = c.dropped,
                    secs = now() - started,
                    "missing-files: check finished"
                ),
                Ok(Err(error)) => {
                    tracing::error!(%error, "missing-files: check stopped; next in a week")
                }
                Err(error) => {
                    tracing::error!(%error, "missing-files: check panicked; next in a week")
                }
            }
            wait = Duration::from_secs(WEEK as u64);
        }
    });
}

/// `POST /v1/admin/maintenance:check-missing-files` — one check now, for
/// an operator who has dealt with a recorded message and does not want its
/// alert to stand until the next weekly one. Same walk and pacing; the
/// weekly schedule is not moved.
pub(crate) async fn check_now_route(
    axum::extract::State(state): axum::extract::State<Arc<FastcoreState>>,
) -> axum::response::Response {
    use axum::response::IntoResponse;
    let started = now();
    match crate::maintenance::hangup::run_blocking(move |_| pass(&state, started, PAUSE)).await {
        Ok(Ok(c)) => {
            tracing::info!(
                walked = c.walked,
                recorded = c.recorded,
                new = c.new,
                dropped = c.dropped,
                secs = now() - started,
                "missing-files: check run by hand finished"
            );
            axum::Json(serde_json::json!({
                "walked": c.walked,
                "recorded": c.recorded,
                "new": c.new,
                "dropped": c.dropped,
            }))
            .into_response()
        }
        Ok(Err(error)) => {
            tracing::error!(%error, "missing-files: check run by hand stopped");
            axum::http::StatusCode::INTERNAL_SERVER_ERROR.into_response()
        }
        Err(error) => {
            tracing::error!(%error, "missing-files: check run by hand panicked");
            axum::http::StatusCode::INTERNAL_SERVER_ERROR.into_response()
        }
    }
}

/// A week after the last finished check, and not sooner than
/// [`AFTER_START`].
fn first_wait(state: &FastcoreState, now: i64) -> Duration {
    let last = match last_check(state) {
        Ok(c) => c.map(|c| c.finished_at),
        Err(error) => {
            tracing::error!(%error, "missing-files: last check unreadable");
            None
        }
    };
    let due_in = last.map_or(0, |t| (t + WEEK - now).max(0));
    Duration::from_secs(due_in as u64).max(AFTER_START)
}

fn last_check(state: &FastcoreState) -> std::io::Result<Option<Check>> {
    state
        .mailbox
        .missing_files_check()?
        .map(|raw| serde_json::from_str(&raw).map_err(std::io::Error::from))
        .transpose()
}

fn records(state: &FastcoreState) -> std::io::Result<HashMap<String, Record>> {
    state
        .mailbox
        .missing_files()?
        .into_iter()
        .map(|(field, raw)| Ok((field, serde_json::from_str(&raw)?)))
        .collect()
}

/// Whether `mid` is still one of `user`'s messages in `tid`.
fn listed(state: &FastcoreState, user: &str, tid: &str, mid: &str) -> std::io::Result<bool> {
    Ok(state
        .mailbox
        .user_thread_message_ids(user, tid)?
        .iter()
        .any(|m| m == mid))
}

/// One check, at `now`.
pub(super) fn pass(
    state: &FastcoreState,
    now: i64,
    pause: Duration,
) -> std::io::Result<CheckCounts> {
    let known = records(state)?;
    let mut seen = HashSet::new();
    let mut new = 0u64;
    let users = state.mailbox.list_account_addresses()?;
    let walked = walk(
        state,
        users,
        None,
        pause,
        |_| true,
        |user, tid, mid| {
            let Some(m) = look(state, user, tid, mid)? else {
                return Ok(());
            };
            // deleted while the walk passed it
            if !listed(state, user, tid, mid)? {
                return Ok(());
            }
            seen.insert(keys::missing_file(user, mid));
            let mut record = m.to_json();
            record["first_seen"] = now.into();
            if state
                .mailbox
                .record_missing_file(user, mid, &record.to_string())?
            {
                new += 1;
                tracing::warn!(
                    event = "message_file_unreadable",
                    %user,
                    thread = %tid,
                    message = %mid,
                    reason = m.reason,
                    "missing-files: a message's file cannot be read"
                );
            }
            Ok(())
        },
    )?
    .walked;
    let mut dropped = 0u64;
    for (field, r) in &known {
        if seen.contains(field) {
            continue;
        }
        // not met by this walk: its file reads again, or it is gone
        let missing = listed(state, &r.user, &r.thread, &r.message)?
            && look(state, &r.user, &r.thread, &r.message)?.is_some();
        if !missing {
            state.mailbox.forget_missing_file(field)?;
            dropped += 1;
        }
    }
    let check = Check {
        finished_at: now,
        walked,
        recorded: known.len() as u64 + new - dropped,
        new,
        dropped,
    };
    state
        .mailbox
        .set_missing_files_check(&serde_json::to_string(&check)?)?;
    Ok(CheckCounts {
        walked,
        recorded: check.recorded,
        new,
        dropped,
    })
}

/// What one check did.
#[derive(Debug, PartialEq, Eq)]
pub(super) struct CheckCounts {
    pub walked: u64,
    pub recorded: u64,
    pub new: u64,
    pub dropped: u64,
}

/// What `/v1/ops/status` says of the check; `None` before the first.
pub(crate) fn status(state: &FastcoreState) -> Option<MissingFilesWire> {
    read_status(state).unwrap_or_else(|error| {
        tracing::error!(%error, "missing-files: records unreadable for the ops status");
        None
    })
}

fn read_status(state: &FastcoreState) -> std::io::Result<Option<MissingFilesWire>> {
    let Some(check) = last_check(state)? else {
        return Ok(None);
    };
    let mut all: Vec<Record> = records(state)?.into_values().collect();
    all.sort_by(|a, b| {
        (a.first_seen, &a.user, &a.message).cmp(&(b.first_seen, &b.user, &b.message))
    });
    let total = all.len() as u64;
    all.truncate(MAX_MISSING_FILE_RECORDS);
    Ok(Some(MissingFilesWire {
        checked_at: check.finished_at,
        total,
        records: all
            .into_iter()
            .map(|r| MissingFileWire {
                user: r.user,
                thread: r.thread,
                message: r.message,
                blob_ref: r.blob_ref,
                reason: r.reason,
                first_seen: r.first_seen,
            })
            .collect(),
    }))
}
