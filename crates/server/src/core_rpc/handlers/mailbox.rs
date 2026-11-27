//! Handlers for `mailrs_core_api::method::mailbox`: a user's folders.

use std::sync::Arc;

use axum::{
    Json,
    extract::{Path, State},
    http::StatusCode,
};

use mailrs_core_api::method::mailbox as wire;

use crate::core_rpc::CoreRpcState;

/// GET /v1/users/{user}/mailboxes
pub async fn list_mailboxes(
    State(state): State<Arc<CoreRpcState>>,
    Path(user): Path<String>,
    axum::extract::Query(query): axum::extract::Query<wire::MailboxQuery>,
) -> Result<Json<wire::ListMailboxesResponse>, StatusCode> {
    let rows = state.mailbox.list_mailboxes(&user).await.map_err(|e| {
        tracing::warn!(error = %e, user = %user, "list_mailboxes failed");
        StatusCode::INTERNAL_SERVER_ERROR
    })?;
    let mut items: Vec<wire::MailboxWire> = rows.iter().map(Into::into).collect();
    items.sort_by_key(|m| (folder_rank(&m.name), m.name.clone()));
    let stored_messages = if query.count_messages {
        let count: i64 = sqlx::query_scalar(
            "SELECT COUNT(*) FROM messages m JOIN mailboxes b ON b.id = m.mailbox_id WHERE b.user_address = $1",
        )
        .bind(&user)
        .fetch_one(&state.pool)
        .await
        .map_err(|e| {
            tracing::warn!(error = %e, user = %user, "mailbox message count failed");
            StatusCode::INTERNAL_SERVER_ERROR
        })?;
        Some(count as u64)
    } else {
        None
    };
    Ok(Json(wire::ListMailboxesResponse {
        items,
        stored_messages,
    }))
}

pub async fn folder_status(
    State(state): State<Arc<CoreRpcState>>,
    Path(user): Path<String>,
) -> Result<Json<Vec<wire::FolderStatus>>, StatusCode> {
    use mailrs_mail_protocols::trash_view::{TrashView, held::HeldView};
    if !state
        .domain
        .get_account_with_hash(&user)
        .await
        .map_err(|_| StatusCode::INTERNAL_SERVER_ERROR)?
        .is_some_and(|(account, _)| account.active)
    {
        return Err(StatusCode::NOT_FOUND);
    }
    state
        .mailbox
        .ensure_default_mailboxes(&user)
        .await
        .map_err(|_| StatusCode::INTERNAL_SERVER_ERROR)?;
    let account = TrashView::new(HeldView::new(crate::protocols::PgAccount::from_core(
        &state, &user,
    )));
    mailrs_core_routes::folder_status::list(&account)
        .await
        .map(|folders| Json(folders.into_iter().map(|(_, status)| status).collect()))
        .map_err(|error| {
            tracing::warn!(%user, %error, "could not read folder status");
            StatusCode::INTERNAL_SERVER_ERROR
        })
}

/// The default folders first, in the order the kevy core lists them, then
/// the user's own by name.
fn folder_rank(name: &str) -> usize {
    const DEFAULTS: [&str; 5] = ["INBOX", "Sent", "Drafts", "Junk", "Trash"];
    DEFAULTS
        .iter()
        .position(|d| *d == name)
        .unwrap_or(DEFAULTS.len())
}
