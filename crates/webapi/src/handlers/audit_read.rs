//! Audited reads of mailbox metadata and content.
//!
//! Distinct from `audit.rs`, which is the recorder these call into. The
//! two were nearly merged by a careless split on 2026-08-02 — the reader
//! is what an operator invokes, the recorder is what makes invoking it
//! leave a trace.
//!
//! Every read of mail writes its audit row first, with `record_required`:
//! when the row cannot be written the read answers 503 and returns no mail.

use std::sync::Arc;

use axum::{
    Json,
    extract::{Extension, Path, State},
    http::StatusCode,
};

use super::management_login::ManagementAdministrator;
use super::management_login::RecentManagement;
use super::management_login::audit_access::{self, Resource};
use crate::WebState;

/// GET /api/admin/audit/accounts — return the registered accounts
/// shaped for the audit panel.
///
/// v2.2-fix (2026-07-09): pre-fix version read from network-kevy set
/// `mailrs:accounts:index` — a legacy key that fastcore never wrote
/// to after the split; the set was empty in prod so the audit page
/// showed "No auditable accounts" even for super-admin. Now calls
/// fastcore's `list_accounts` RPC (embedded kevy — where the
/// accounts actually live). Populates address / domain / display_name
/// / active shape the frontend `AuditAccount` type expects.
pub(crate) async fn audit_accounts(
    _: RecentManagement,
    State(state): State<Arc<WebState>>,
    Extension(operator): Extension<ManagementAdministrator>,
) -> Result<Json<serde_json::Value>, StatusCode> {
    super::audit::record_required(&operator.id, "audit.list_accounts", "instance", "via web")?;
    let accounts = state
        .core
        .list_accounts()
        .await
        .map_err(|_| StatusCode::INTERNAL_SERVER_ERROR)?;
    let items: Vec<serde_json::Value> = accounts
        .items
        .into_iter()
        .map(|a| {
            serde_json::json!({
                "address": a.address,
                "domain": a.domain,
                "display_name": a.display_name,
                "active": a.active,
            })
        })
        .collect();
    Ok(Json(serde_json::json!({ "items": items })))
}

/// Which account an audit read is about. `user` is the original name and
/// `target_user` the one the admin page and the MCP tools send; both work
/// so links already handed around keep resolving.
#[derive(Debug, serde::Deserialize)]
pub struct AuditConversationsQuery {
    #[serde(alias = "target_user")]
    pub user: Option<String>,
    #[serde(default = "default_audit_conv_limit")]
    pub limit: u32,
}

pub(crate) fn default_audit_conv_limit() -> u32 {
    100
}

fn core_status(e: mailrs_core_api::error::CoreApiError) -> StatusCode {
    StatusCode::from_u16(e.status_code()).unwrap_or(StatusCode::INTERNAL_SERVER_ERROR)
}

pub(super) async fn mailbox_identity(
    state: &WebState,
    address: &str,
) -> Result<mailrs_core_api::method::admin::AccountIdentity, StatusCode> {
    let principal = state
        .core
        .login_principal(address)
        .await
        .map_err(core_status)?;
    if !principal.active {
        return Err(StatusCode::NOT_FOUND);
    }
    principal.identity.ok_or(StatusCode::CONFLICT)
}

/// GET /api/admin/audit/conversations?user=&limit= — list threads
/// for the target user via fastcore RPC. Same shape as normal
/// `/api/conversations` but scoped to any user.
pub(crate) async fn audit_conversations(
    _: RecentManagement,
    State(state): State<Arc<WebState>>,
    Extension(operator): Extension<ManagementAdministrator>,
    axum::extract::Query(q): axum::extract::Query<AuditConversationsQuery>,
) -> Result<Json<serde_json::Value>, StatusCode> {
    list_metadata(&state, &operator, q, "via web").await
}

pub(super) async fn list_metadata(
    state: &WebState,
    operator: &ManagementAdministrator,
    q: AuditConversationsQuery,
    channel: &str,
) -> Result<Json<serde_json::Value>, StatusCode> {
    let Some(target) = q.user else {
        return Ok(Json(serde_json::json!({ "items": [] })));
    };
    let target = target.to_ascii_lowercase();
    let identity = mailbox_identity(state, &target).await?;
    crate::handlers::audit::record_required(
        &operator.id,
        "audit.list_conversations",
        &identity.mailbox_id.0.to_string(),
        channel,
    )?;
    let req = mailrs_core_api::method::conversation::ListConversationsRequest {
        filter: mailrs_core_api::types::ConversationFilter {
            limit: q.limit,
            ..Default::default()
        },
    };
    let resp = state
        .core
        .list_conversations(&target, &req)
        .await
        .map_err(core_status)?;
    if mailbox_identity(state, &target).await? != identity {
        return Err(StatusCode::CONFLICT);
    }
    let items: Vec<serde_json::Value> = resp.items.into_iter().map(summary_json).collect();
    Ok(Json(serde_json::json!({
        "user": target,
        "items": items,
    })))
}

fn summary_json(c: mailrs_core_api::types::ConversationSummaryWire) -> serde_json::Value {
    serde_json::json!({
        "thread_id": c.thread_id,
        "subject": c.subject,
        "participants": c.participants,
        "message_count": c.message_count,
        "last_date": c.last_date,
        "category":c.category,
        // Older audit clients expect the field. Body previews require content access.
        "snippet": "",
    })
}

#[derive(Debug, serde::Deserialize)]
pub struct AuditConvMessagesQuery {
    #[serde(alias = "target_user")]
    pub user: String,
}

/// GET /api/admin/audit/conversations/{thread_id}?user= — the thread's
/// summary row as the target user sees it, read through the core like
/// the list. The message list is `.../messages`.
pub(crate) async fn audit_conversation_detail(
    _: RecentManagement,
    State(state): State<Arc<WebState>>,
    Extension(operator): Extension<ManagementAdministrator>,
    Path(thread_id): Path<String>,
    axum::extract::Query(q): axum::extract::Query<AuditConvMessagesQuery>,
) -> Result<Json<serde_json::Value>, StatusCode> {
    let target = q.user.to_ascii_lowercase();
    let identity = mailbox_identity(&state, &target).await?;
    super::audit::record_required(
        &operator.id,
        "audit.read_thread_metadata",
        &identity.mailbox_id.0.to_string(),
        &thread_id,
    )?;
    let req = mailrs_core_api::method::conversation::ConversationsByIdsRequest {
        thread_ids: vec![thread_id.clone()],
        folder: None,
    };
    let resp = state
        .core
        .conversations_by_thread_ids(&target, &req)
        .await
        .map_err(core_status)?;
    if mailbox_identity(&state, &target).await? != identity {
        return Err(StatusCode::CONFLICT);
    }
    let summary = resp.items.into_iter().next().ok_or(StatusCode::NOT_FOUND)?;
    Ok(Json(summary_json(summary)))
}

/// GET /api/admin/audit/conversations/{thread_id}/messages?user=
/// — the thread's messages as the target user has them, bodies and
/// attachment metadata included (the same enrichment the MCP
/// `audit_read_thread` tool returns).
pub(crate) async fn audit_conversation_messages(
    _: RecentManagement,
    headers: axum::http::HeaderMap,
    State(state): State<Arc<WebState>>,
    Extension(admin): Extension<ManagementAdministrator>,
    Path(thread_id): Path<String>,
    axum::extract::Query(q): axum::extract::Query<AuditConvMessagesQuery>,
) -> Result<Json<serde_json::Value>, StatusCode> {
    read_thread(&state, &admin, &headers, thread_id, q, "web").await
}

pub(super) async fn read_thread(
    state: &WebState,
    admin: &ManagementAdministrator,
    headers: &axum::http::HeaderMap,
    thread_id: String,
    q: AuditConvMessagesQuery,
    channel: &str,
) -> Result<Json<serde_json::Value>, StatusCode> {
    let target = q.user.to_ascii_lowercase();
    let resource = Resource::Thread(thread_id.clone());
    let grant = audit_access::authorize(state, headers, &target, &resource).await?;
    audit_access::record_read(&admin.id, &grant, channel)?;
    let resp = state
        .core
        .list_thread_messages(&target, &thread_id)
        .await
        .map_err(core_status)?;
    let maildir_root = std::env::var("MAILRS_MAILDIR").unwrap_or_else(|_| "/data/maildir".into());
    let store = mailrs_message_store::MaildirStore;
    let mut items = Vec::with_capacity(resp.items.len());
    for w in resp.items {
        items.push(
            crate::handlers::conversations::enrich_with_body_public(
                &store,
                &maildir_root,
                &target,
                w,
            )
            .await,
        );
    }
    audit_access::authorize(state, headers, &target, &resource).await?;
    Ok(Json(serde_json::json!({
        "thread_id": thread_id,
        "user": target,
        "items": items,
    })))
}

/// GET /api/admin/audit/messages/{uid}/raw?user= — fetch raw envelope
/// bytes for a message under the target user. Reads maildir.
pub(crate) async fn audit_message_raw(
    _: RecentManagement,
    headers: axum::http::HeaderMap,
    State(state): State<Arc<WebState>>,
    Extension(admin): Extension<ManagementAdministrator>,
    Path(uid): Path<u32>,
    axum::extract::Query(q): axum::extract::Query<AuditConvMessagesQuery>,
) -> Result<axum::response::Response, StatusCode> {
    let target = q.user.to_ascii_lowercase();
    let resource = Resource::Raw(uid);
    let grant = audit_access::authorize(&state, &headers, &target, &resource).await?;
    audit_access::record_read(&admin.id, &grant, "web")?;
    let wire = state
        .core
        .get_message_by_uid_for_user(&target, uid)
        .await
        .map_err(|e| StatusCode::from_u16(e.status_code()).unwrap_or(StatusCode::NOT_FOUND))?;
    let maildir_root = std::env::var("MAILRS_MAILDIR").unwrap_or_else(|_| "/data/maildir".into());
    let Some((path, id)) =
        crate::handlers::messages::blob_ref_location(&maildir_root, &target, &wire.blob_ref)
    else {
        return Err(StatusCode::NOT_FOUND);
    };
    use mailrs_message_store::MessageStore;
    let fetched = mailrs_message_store::MaildirStore.fetch(&path, &id).await;
    audit_access::authorize(&state, &headers, &target, &resource).await?;
    match fetched {
        Ok(Some(bytes)) => axum::response::Response::builder()
            .status(StatusCode::OK)
            .header("content-type", "message/rfc822")
            .body(axum::body::Body::from(bytes))
            .map_err(|_| StatusCode::INTERNAL_SERVER_ERROR),
        _ => Err(StatusCode::NOT_FOUND),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn query<T: serde::de::DeserializeOwned>(qs: &str) -> T {
        let uri: axum::http::Uri = format!("/x?{qs}").parse().unwrap();
        axum::extract::Query::<T>::try_from_uri(&uri).unwrap().0
    }

    #[test]
    fn audit_queries_accept_user_and_target_user() {
        let by_user: AuditConversationsQuery = query("user=a%40b.c&limit=5");
        let by_target: AuditConversationsQuery = query("target_user=a%40b.c");
        assert_eq!(by_user.user.as_deref(), Some("a@b.c"));
        assert_eq!(by_user.limit, 5);
        assert_eq!(by_target.user.as_deref(), Some("a@b.c"));
        assert_eq!(by_target.limit, 100);
        let m: AuditConvMessagesQuery = query("target_user=x%40y.z");
        assert_eq!(m.user, "x@y.z");
        let m: AuditConvMessagesQuery = query("user=x%40y.z");
        assert_eq!(m.user, "x@y.z");
    }
}
