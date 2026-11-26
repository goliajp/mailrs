//! Report each reader's copy once, using the category their inbox shows.
use axum::{Json, extract::State, http::StatusCode};
use mailrs_intake::spoof_landing::{MessageCopy, Report};
use mailrs_mailbox::pg::{Held, ThreadQuery};
use std::{collections::HashMap, sync::Arc};

use crate::core_rpc::CoreRpcState;

pub async fn report(State(state): State<Arc<CoreRpcState>>) -> Result<Json<Report>, StatusCode> {
    let host = state
        .authserv_id
        .as_ref()
        .ok_or(StatusCode::SERVICE_UNAVAILABLE)?;
    let accounts: Vec<String> = sqlx::query_scalar("SELECT address FROM accounts ORDER BY address")
        .fetch_all(&state.pool)
        .await
        .map_err(super::failed("list accounts", ""))?;
    let hosted = state
        .domain
        .list_domains()
        .await
        .map_err(|err| {
            tracing::error!(%err, "list domains for spoof report failed");
            StatusCode::INTERNAL_SERVER_ERROR
        })?
        .into_iter()
        .map(|d| d.name.to_ascii_lowercase())
        .collect();
    let mut report = Report::new(accounts.len(), hosted);
    for user in accounts {
        let root = crate::body::user_root(&state.maildir_root, &user)
            .map_err(|_| StatusCode::INTERNAL_SERVER_ERROR)?;
        let mut cursor: Option<(String, String)> = None;
        loop {
            // A copy in two folders is one message for this reader. For mail
            // without a Message-ID use the same row key as thread_rows.
            let rows: Vec<(String, String, String)> = sqlx::query_as(
                "SELECT DISTINCT ON (m.thread_id, COALESCE(NULLIF(m.message_id,''),m.id::text))
                    m.thread_id, COALESCE(NULLIF(m.message_id,''),m.id::text), m.maildir_id
                 FROM messages m JOIN mailboxes b ON b.id = m.mailbox_id
                 WHERE b.user_address = $1 AND ($2::text IS NULL OR
                    (m.thread_id, COALESCE(NULLIF(m.message_id,''),m.id::text)) > ($2,$3))
                 ORDER BY 1, 2, m.id LIMIT 128",
            )
            .bind(&user)
            .bind(cursor.as_ref().map(|c| &c.0))
            .bind(cursor.as_ref().map(|c| &c.1))
            .fetch_all(&state.pool)
            .await
            .map_err(super::failed("read mail for spoof report", &user))?;
            let Some((thread, mid, _)) = rows.last() else {
                break;
            };
            cursor = Some((thread.clone(), mid.clone()));
            let mut ids: Vec<_> = rows.iter().map(|r| r.0.clone()).collect();
            ids.dedup();
            let query = ThreadQuery {
                thread_ids: Some(&ids),
                archived: None,
                trashed: None,
                held: Held::Include,
                ..ThreadQuery::all(&user)
            };
            let categories: HashMap<_, _> = state
                .mailbox
                .thread_rows(&query)
                .await
                .map_err(super::failed("read thread categories", &user))?
                .into_iter()
                .map(|r| (r.thread_id, r.category))
                .collect();
            let (user, root, host) = (user.clone(), root.clone(), host.clone());
            report = tokio::task::spawn_blocking(move || {
                for (thread, message, blob) in rows {
                    if let Some(category) = categories.get(&thread) {
                        report.scan(
                            &root,
                            &host,
                            MessageCopy {
                                user: &user,
                                thread: &thread,
                                message: &message,
                                blob: &blob,
                                category,
                            },
                        );
                    }
                }
                report
            })
            .await
            .map_err(|_| StatusCode::INTERNAL_SERVER_ERROR)?;
        }
    }
    Ok(Json(report))
}
