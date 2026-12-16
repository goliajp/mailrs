//! `/api/conversations*` REST handlers — thin shims that delegate to the
//! core RPC client.

use std::sync::Arc;

use axum::{
    Json,
    extract::{Extension, Path, Query, State},
    http::StatusCode,
};
use mailrs_core_api::method::conversation as wire;

use crate::WebState;

// Split by subject on 2026-08-02. Re-exported so the router keeps
// naming `handlers::conversations::…`.
pub use crate::handlers::conversation_body::*;
pub use crate::handlers::conversation_verbs::*;

/// Resolved user identity carried via axum Extension by the auth layer
/// (set by `session::session_auth_middleware`).
#[derive(Debug, Clone)]
pub struct AuthedUser(pub String);

/// Optional display name from the session blob — set by the auth layer
/// when available, blank when the dev fallback header path is used.
#[derive(Debug, Clone, Default)]
pub struct AuthedDisplayName(pub String);

mod query;
mod response;

pub use query::ListQuery;
pub use response::ConversationResponse;

pub(crate) async fn get_conversations(
    State(state): State<Arc<WebState>>,
    Extension(AuthedUser(user)): Extension<AuthedUser>,
    service: Option<Extension<crate::session::service::ServiceCaller>>,
    Query(q): Query<ListQuery>,
) -> Result<Json<Vec<ConversationResponse>>, StatusCode> {
    if q.before_ts.is_some() && q.cursor.is_some() {
        return Err(StatusCode::BAD_REQUEST);
    }
    let req = wire::ListConversationsRequest { filter: q.filter() };
    let resp = state
        .core
        .list_conversations(&user, &req)
        .await
        .map_err(map_err)?;
    let mut rows: Vec<ConversationResponse> = resp.items.into_iter().map(Into::into).collect();
    if service.is_some_and(|Extension(caller)| !caller.read_content) {
        for row in &mut rows {
            row.snippet.clear();
        }
    }
    Ok(Json(rows))
}

/// GET /api/conversations/categories — return bare `Vec<CategoryCount>`
/// (monolith shape, not wrapped in `{"categories": [...]}`).
pub async fn get_categories(
    State(state): State<Arc<WebState>>,
    Extension(AuthedUser(user)): Extension<AuthedUser>,
) -> Result<Json<Vec<wire::CategoryCount>>, StatusCode> {
    state
        .core
        .conversation_categories(&user)
        .await
        .map(|r| Json(r.categories))
        .map_err(map_err)
}

/// GET /api/mail/sent — one row per outbound message (not per thread),
/// newest first, each carrying the recipient (To) + thread_id + uid so
/// the Sent view lists every sent message and a click focuses it.
pub async fn list_sent_messages(
    State(state): State<Arc<WebState>>,
    Extension(AuthedUser(user)): Extension<AuthedUser>,
) -> Result<Json<Vec<mailrs_core_api::method::thread::SentMessageSummary>>, StatusCode> {
    let resp = state
        .core
        .list_sent_messages(&user)
        .await
        .map_err(map_err)?;
    Ok(Json(resp.items))
}

/// GET /api/conversations/{thread_id} — return `Vec<ThreadMessageResponse>`
/// with monolith's exact wire shape (attachments, text_body, ...) so the
/// React UI can safely reach into arrays without null-guards.
pub async fn get_thread_messages(
    State(state): State<Arc<WebState>>,
    Extension(AuthedUser(user)): Extension<AuthedUser>,
    Path(thread_id): Path<String>,
) -> Result<Json<Vec<ThreadMessageResponse>>, StatusCode> {
    Ok(Json(thread_messages_for(&state, &user, &thread_id).await?))
}

/// The thread's messages, enriched from maildir.
///
/// Split out of the handler so a second caller can read the same rows
/// the client sees. `POST /api/mail/unsubscribe` needs the message's
/// own `List-Unsubscribe` header, and taking it from here rather than
/// from the request body is what stops the endpoint being a request
/// forwarder pointed at any URL a caller names.
pub(crate) async fn thread_messages_for(
    state: &Arc<WebState>,
    user: &str,
    thread_id: &str,
) -> Result<Vec<ThreadMessageResponse>, StatusCode> {
    let resp = state
        .core
        .list_thread_messages(user, thread_id)
        .await
        .map_err(map_err)?;
    let maildir_root = std::env::var("MAILRS_MAILDIR").unwrap_or_else(|_| "/data/maildir".into());
    let store = mailrs_message_store::MaildirStore;
    let mut items = Vec::with_capacity(resp.items.len());
    for w in resp.items {
        items.push(enrich_with_body(&store, &maildir_root, user, w).await);
    }
    Ok(items)
}

/// GET /api/conversations/unseen-count — `{"count", "inbox", "np"}`: the
/// unread conversations outside Junk, and how many of them each of the
/// Inbox and Notifications & Promotions lists.
pub async fn get_unseen_count(
    State(state): State<Arc<WebState>>,
    Extension(AuthedUser(user)): Extension<AuthedUser>,
) -> Result<Json<serde_json::Value>, StatusCode> {
    state
        .core
        .unseen_count(&user)
        .await
        .map(|r| Json(serde_json::json!({ "count": r.count, "inbox": r.inbox, "np": r.np })))
        .map_err(map_err)
}

pub(crate) fn map_err(e: mailrs_core_api::error::CoreApiError) -> StatusCode {
    let code = e.status_code();
    StatusCode::from_u16(code).unwrap_or(StatusCode::INTERNAL_SERVER_ERROR)
}

#[cfg(test)]
mod tests;
