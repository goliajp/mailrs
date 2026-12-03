//! Durable PostgreSQL attachment text backfill. A batch is at most eight
//! message copies. Queue writes and the cursor advance together. A stale
//! worker loses its revision check if another worker or an operator intervenes.
use std::{sync::Arc, time::Duration};

use mailrs_intake::attachment_text::{
    self, AttachmentTextStore,
    backfill::{Found, Progress, RunState, Select, Tally, own_rss},
};
use serde::{Deserialize, Serialize};
use serde_json::Value;

use super::attachment_backfill::classify;
use crate::{attachment_text::PgAttachmentText, core_rpc::CoreRpcState, pg::BackendPool};

type Result<T> = std::result::Result<T, Box<dyn std::error::Error + Send + Sync>>;
type CopyKey = (String, String, String);

#[derive(Default, Serialize, Deserialize)]
struct Checkpoint {
    progress: Progress,
    cursor: Option<CopyKey>,
    waiting: Vec<(String, String)>,
}

fn answer(p: Progress) -> Result<Value> {
    let mut value = serde_json::to_value(&p)?;
    value["alive"] = (p.state == RunState::Running).into();
    Ok(value)
}

async fn load(pool: &BackendPool) -> Result<Option<(i64, Checkpoint)>> {
    let row: Option<(i64, String)> =
        sqlx::query_as("SELECT revision, checkpoint FROM attachment_text_backlog WHERE id=1")
            .fetch_optional(pool)
            .await?;
    row.map(|(rev, raw)| Ok((rev, serde_json::from_str(&raw)?)))
        .transpose()
}

pub(super) async fn status(pool: &BackendPool) -> Result<Value> {
    match load(pool).await? {
        Some((_, checkpoint)) => answer(checkpoint.progress),
        None => Ok(Value::Null),
    }
}

pub(super) async fn control(
    state: &CoreRpcState,
    stop: bool,
    max_mb: Option<u64>,
) -> Result<Value> {
    #[cfg(feature = "spg")]
    let _guard = state.attachment_backlog_lock.lock().await;
    let mut tx = state.pool.begin().await?;
    let now = chrono::Utc::now().timestamp();
    if !stop {
        sqlx::query("INSERT INTO attachment_text_backlog (id,revision,checkpoint) VALUES (1,0,$1) ON CONFLICT (id) DO NOTHING")
            .bind(serde_json::to_string(&Checkpoint::default())?).execute(&mut *tx).await?;
    }
    let raw: Option<(String,)> =
        sqlx::query_as("SELECT checkpoint FROM attachment_text_backlog WHERE id=1 FOR UPDATE")
            .fetch_optional(&mut *tx)
            .await?;
    let Some((raw,)) = raw else {
        return Ok(Value::Null);
    };
    let mut cp: Checkpoint = serde_json::from_str(&raw)?;
    if stop {
        if cp.progress.state == RunState::Running {
            cp.progress.state = RunState::Stopped;
        }
    } else {
        if cp.progress.state == RunState::Done {
            cp = Checkpoint::default();
        }
        if cp.progress.started_at == 0 {
            cp.progress.started_at = now;
        }
        cp.progress.state = RunState::Running;
        cp.progress.max_rss_bytes = max_mb.unwrap_or(3584).saturating_mul(1024 * 1024);
    }
    cp.progress.updated_at = now;
    sqlx::query("UPDATE attachment_text_backlog SET revision=revision+1, checkpoint=$1 WHERE id=1")
        .bind(serde_json::to_string(&cp)?)
        .execute(&mut *tx)
        .await?;
    tx.commit().await?;
    answer(cp.progress)
}

// Poll the persisted state after startup as well as between batches. Database
// downtime leaves the checkpoint in place. A later connection resumes the walk.
pub(crate) fn spawn(state: Arc<CoreRpcState>) {
    tokio::spawn(async move {
        loop {
            if let Err(error) = step(&state).await {
                tracing::warn!(%error, "attachment backlog checkpoint unavailable; retrying");
            }
            tokio::time::sleep(Duration::from_secs(2)).await;
        }
    });
}

async fn inspect(state: &CoreRpcState, cp: &mut Checkpoint) -> Result<Vec<(String, String)>> {
    let store = PgAttachmentText {
        mailbox: state.mailbox.clone(),
        maildir_root: state.maildir_root.clone(),
        net_url: state.net_url.clone(),
    };
    for (user, mid) in &cp.waiting {
        if store.queued(user, mid).await? {
            return Ok(Vec::new());
        }
    }
    let cursor = cp.cursor.as_ref();
    let copies: Vec<CopyKey> = sqlx::query_as(
        "SELECT DISTINCT b.user_address, m.thread_id, m.message_id
         FROM messages m JOIN mailboxes b ON b.id=m.mailbox_id JOIN accounts a ON a.address=b.user_address
         WHERE a.deleted_at IS NULL AND ($1::text IS NULL OR (b.user_address,m.thread_id,m.message_id) > ($1,$2,$3))
         ORDER BY b.user_address,m.thread_id,m.message_id LIMIT 8")
        .bind(cursor.map(|k| &k.0)).bind(cursor.map(|k| &k.1)).bind(cursor.map(|k| &k.2))
        .fetch_all(&state.pool).await?;
    let mut queue = Vec::new();
    let mut waiting = Vec::new();
    let mut tally = Tally::default();
    for (user, _, mid) in &copies {
        let found = classify(&store, user, mid, attachment_text::version_here()).await?;
        tally.add(&found);
        if found.selected(Select::Text) {
            queue.push((user.clone(), mid.clone()));
            waiting.push((user.clone(), mid.clone()));
        } else if found == Found::Queued {
            waiting.push((user.clone(), mid.clone()));
        }
    }
    if let Some(last) = copies.last() {
        cp.progress.after_user = Some(last.0.clone());
        cp.progress.after_thread = Some(last.1.clone());
        cp.cursor = Some(last.clone());
        cp.progress.batches += 1;
    } else {
        cp.progress.state = RunState::Done;
    }
    cp.waiting = waiting;
    cp.progress.messages_walked += tally.walked;
    cp.progress.already_done += tally.already_done;
    cp.progress.already_queued += tally.already_queued;
    cp.progress.never_read += tally.never_read;
    cp.progress.outdated_text += tally.outdated_text;
    cp.progress.no_file += tally.no_file;
    Ok(queue)
}

pub(crate) async fn step(state: &CoreRpcState) -> Result<()> {
    #[cfg(feature = "spg")]
    let _guard = state.attachment_backlog_lock.lock().await;
    let Some((rev, mut cp)) = load(&state.pool).await? else {
        return Ok(());
    };
    if cp.progress.state != RunState::Running {
        return Ok(());
    }
    cp.progress.rss_bytes = own_rss();
    let queue = if cp
        .progress
        .rss_bytes
        .is_none_or(|rss| rss > cp.progress.max_rss_bytes)
    {
        cp.progress.state = RunState::PausedMemory;
        Vec::new()
    } else {
        match inspect(state, &mut cp).await {
            Ok(queue) => queue,
            Err(error) => {
                tracing::warn!(%error, "attachment backlog paused on storage error");
                cp.progress.state = RunState::PausedStorage;
                Vec::new()
            }
        }
    };
    let mut tx = state.pool.begin().await?;
    // Claim the observed revision with a write before publishing its queue.
    // Two workers may finish inspecting the same checkpoint concurrently.
    let claimed: Option<(i64,)> = sqlx::query_as(
        "UPDATE attachment_text_backlog SET revision=revision+1 WHERE id=1 AND revision=$1 RETURNING revision",
    )
    .bind(rev)
    .fetch_optional(&mut *tx)
    .await?;
    if claimed.is_none() {
        tx.rollback().await?;
        return Ok(());
    }
    for (user, mid) in queue {
        let added: Option<(String,)> = sqlx::query_as("INSERT INTO attachment_text_queue (user_address,message_id) VALUES ($1,$2) ON CONFLICT (user_address,message_id) DO NOTHING RETURNING message_id")
            .bind(user).bind(mid).fetch_optional(&mut *tx).await?;
        cp.progress.queued += u64::from(added.is_some());
    }
    cp.progress.updated_at = chrono::Utc::now().timestamp();
    sqlx::query("UPDATE attachment_text_backlog SET checkpoint=$1 WHERE id=1")
        .bind(serde_json::to_string(&cp)?)
        .execute(&mut *tx)
        .await?;
    tx.commit().await?;
    Ok(())
}
