//! `/api/mail/*` REST handlers — fastcore-native.
//!
//! The folder list and a folder's messages (fastcore RPC → kevy zsets).
//! Everything else lives in `handlers::prefs` or `handlers::conversations`.

use std::sync::Arc;

use axum::{
    Json,
    extract::{Extension, State},
    http::StatusCode,
};

use crate::WebState;
use crate::handlers::conversations::AuthedUser;

fn map_err(e: mailrs_core_api::error::CoreApiError) -> StatusCode {
    StatusCode::from_u16(e.status_code()).unwrap_or(StatusCode::INTERNAL_SERVER_ERROR)
}

/// GET /api/mail/folders/{name}/messages — thread summaries for a
/// folder (INBOX / Sent / etc). Fastcore lists via
/// `list_conversations` with the folder filter.
pub async fn list_folder_messages(
    State(state): State<Arc<WebState>>,
    Extension(AuthedUser(user)): Extension<AuthedUser>,
    axum::extract::Path(name): axum::extract::Path<String>,
) -> Result<Json<serde_json::Value>, StatusCode> {
    let req = mailrs_core_api::method::conversation::ListConversationsRequest {
        filter: mailrs_core_api::types::ConversationFilter {
            limit: 100,
            folder: Some(name.clone()),
            ..Default::default()
        },
    };
    let resp = state
        .core
        .list_conversations(&user, &req)
        .await
        .map_err(|e| {
            axum::http::StatusCode::from_u16(e.status_code())
                .unwrap_or(axum::http::StatusCode::INTERNAL_SERVER_ERROR)
        })?;
    let items: Vec<serde_json::Value> = resp
        .items
        .into_iter()
        .map(|c| {
            serde_json::json!({
                "thread_id": c.thread_id,
                "subject": c.subject,
                "participants": c.participants,
                "message_count": c.message_count,
                "unread_count": c.unread_count,
                "last_date": c.last_date,
            })
        })
        .collect();
    Ok(Json(serde_json::json!({
        "folder": name,
        "items": items,
    })))
}

/// The same folder names, visible copies and unread flags as the user's IMAP client.
pub async fn get_folders(
    State(state): State<Arc<WebState>>,
    Extension(AuthedUser(user)): Extension<AuthedUser>,
) -> Result<Json<Vec<mailrs_core_api::method::mailbox::FolderStatus>>, StatusCode> {
    state
        .core
        .folder_status(&user)
        .await
        .map(Json)
        .map_err(map_err)
}
