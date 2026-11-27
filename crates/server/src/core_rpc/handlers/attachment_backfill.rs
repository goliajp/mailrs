//! Inspect stored attachments and queue missing QR work in the PostgreSQL core.

use std::{io, sync::Arc, time::Duration};

use axum::{
    Json,
    extract::{Query, State},
    http::StatusCode,
    response::{IntoResponse, Response},
};
use mailrs_intake::attachment_text::{
    self, AttachmentTextStore,
    backfill::{BackfillQuery, Found, Select, Tally},
};
use serde_json::json;

use crate::{attachment_text::PgAttachmentText, core_rpc::CoreRpcState};

pub(super) async fn classify(
    store: &PgAttachmentText,
    user: &str,
    mid: &str,
    version: u32,
) -> io::Result<Found> {
    let Some(raw) = store.raw(user, mid).await? else {
        return Ok(Found::NoFile);
    };
    let readable = tokio::task::spawn_blocking(move || {
        attachment_text::may_carry_readable(&raw) && attachment_text::reads_anything(&raw)
    })
    .await?;
    if !readable {
        return Ok(Found::NothingReadable);
    }
    let previous = store.state(mid).await?;
    if let Some(done) = previous.as_ref()
        && attachment_text::covers(done.version, version)
    {
        return Ok(Found::Done(done.clone()));
    }
    if store.queued(user, mid).await? {
        return Ok(Found::Queued);
    }
    Ok(match previous {
        Some(done) if attachment_text::lacks_only_qr(done.version, version) => Found::QrOnly,
        other => Found::Text {
            read_before: other.is_some(),
        },
    })
}

pub async fn handle(
    State(state): State<Arc<CoreRpcState>>,
    Query(q): Query<BackfillQuery>,
) -> Response {
    let Some(select) = q.select else {
        return (
            StatusCode::BAD_REQUEST,
            "select=qr_only, select=text or select=status",
        )
            .into_response();
    };
    let result = if select == Select::Status {
        super::attachment_backlog::status(&state.pool).await
    } else if select == Select::Text && (q.stop || !q.dry_run) {
        super::attachment_backlog::control(&state.pool, q.stop, q.max_rss_mb).await
    } else {
        walk(&state, select, &q).await
    };
    match result {
        Ok(out) => Json(out).into_response(),
        Err(error) => {
            tracing::error!(%error, "attachment backfill could not scan or queue mail");
            StatusCode::INTERNAL_SERVER_ERROR.into_response()
        }
    }
}

async fn walk(
    state: &CoreRpcState,
    select: Select,
    q: &BackfillQuery,
) -> Result<serde_json::Value, Box<dyn std::error::Error + Send + Sync>> {
    let store = PgAttachmentText {
        mailbox: state.mailbox.clone(),
        maildir_root: state.maildir_root.clone(),
        net_url: state.net_url.clone(),
    };
    let mut users: Vec<String> =
        sqlx::query_scalar("SELECT address FROM accounts WHERE deleted_at IS NULL")
            .fetch_all(&state.pool)
            .await?;
    users.sort();
    let accounts = users.len();
    let after = q.after_user.as_ref().zip(q.after_thread.as_ref());
    let version = attachment_text::version_here();
    let mut tally = Tally::default();
    let mut next = None;
    let mut done = true;
    let mut queued = 0_u64;
    'accounts: for user in users {
        if after.is_some_and(|(u, _)| &user < u) {
            continue;
        }
        let mut cursor = after.filter(|(u, _)| *u == &user).map(|(_, t)| t.clone());
        loop {
            let threads: Vec<(String,)> = sqlx::query_as(
                "SELECT DISTINCT m.thread_id FROM messages m JOIN mailboxes b ON b.id=m.mailbox_id
                 WHERE b.user_address=$1 AND ($2::text IS NULL OR m.thread_id > $2)
                 ORDER BY m.thread_id LIMIT 64",
            )
            .bind(&user)
            .bind(cursor.as_deref())
            .fetch_all(&state.pool)
            .await?;
            if threads.is_empty() {
                break;
            }
            for (thread,) in threads {
                if tally.walked >= q.limit {
                    done = false;
                    break 'accounts;
                }
                for mid in state
                    .mailbox
                    .conversation_message_ids(&user, &thread)
                    .await?
                {
                    if (tally.walked + 1).is_multiple_of(100) {
                        tokio::time::sleep(Duration::from_millis(q.pause_ms)).await;
                    }
                    let found = classify(&store, &user, &mid, version).await?;
                    if !q.dry_run && found.selected(select) {
                        store.queue(&user, &mid).await?;
                        queued += 1;
                    }
                    tally.add(&found);
                }
                next = Some(json!({ "user": user, "thread": thread }));
                cursor = Some(thread);
            }
        }
    }
    let mut out = tally.json();
    out.as_object_mut().expect("tally is an object").extend([
        ("select".into(), json!(select)),
        ("done".into(), json!(done)),
        ("next_after".into(), json!(next)),
        ("dry_run".into(), json!(q.dry_run)),
        ("accounts".into(), json!(accounts)),
        ("version".into(), json!(version)),
        ("queued".into(), json!(queued)),
    ]);
    if select == Select::Text {
        out["backlog"] = super::attachment_backlog::status(&state.pool).await?;
    }
    Ok(out)
}
