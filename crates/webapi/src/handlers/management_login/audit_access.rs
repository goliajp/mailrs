//! A short-lived read authorization belongs to the issuing passkey session,
//! one mailbox incarnation, and either one thread or one raw message.
use super::{ManagementAdministrator, RecentManagement, SESSION, read_cookie, reference};
use crate::{
    WebState,
    handlers::{audit::record_required, audit_read::mailbox_identity, kevy_util::with_kevy},
};
use axum::{
    Extension, Json,
    extract::{Path, State},
    http::{HeaderMap, StatusCode},
};
use serde::{Deserialize, Serialize};
use std::{sync::Arc, time::Duration};
use uuid::Uuid;

const SECONDS: u64 = 300;

#[derive(Clone, Debug, PartialEq, Eq, Deserialize, Serialize)]
#[serde(rename_all = "snake_case", deny_unknown_fields)]
pub(crate) enum Resource {
    Thread(String),
    Raw(u32),
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct Request {
    user: String,
    resource: Resource,
    reason: String,
}

#[derive(Deserialize, Serialize)]
pub(crate) struct Grant {
    id: Uuid,
    mailbox: String,
    resource: Resource,
    reason: String,
    expires_at: i64,
}

fn key(headers: &HeaderMap, id: Uuid) -> Result<String, StatusCode> {
    let cookie = read_cookie(headers, SESSION)?;
    Ok(reference("audit-access", &format!("{cookie}.{id}")))
}

fn log(actor: &str, action: &str, grant: &Grant) -> Result<(), StatusCode> {
    let detail = serde_json::to_string(grant).map_err(|_| StatusCode::INTERNAL_SERVER_ERROR)?;
    record_required(actor, action, &grant.mailbox, &detail)
}

pub(crate) async fn issue(
    _: RecentManagement,
    State(state): State<Arc<WebState>>,
    Extension(admin): Extension<ManagementAdministrator>,
    headers: HeaderMap,
    Json(request): Json<Request>,
) -> Result<(StatusCode, Json<Grant>), StatusCode> {
    let reason = request.reason.trim();
    if reason.is_empty()
        || reason.chars().count() > 500
        || reason.chars().any(char::is_control)
        || matches!(&request.resource, Resource::Thread(id) if id.is_empty() || id.len()>1024 || id.chars().any(char::is_control))
        || matches!(request.resource, Resource::Raw(0))
    {
        return Err(StatusCode::UNPROCESSABLE_ENTITY);
    }
    let identity = mailbox_identity(&state, &request.user.to_ascii_lowercase()).await?;
    let id = Uuid::new_v4();
    let key = key(&headers, id)?;
    let grant = Grant {
        id,
        resource: request.resource,
        mailbox: identity.mailbox_id.0.to_string(),
        reason: reason.to_owned(),
        expires_at: chrono::Utc::now().timestamp() + SECONDS as i64,
    };
    log(&admin.id, "audit.access.issue.requested", &grant)?;
    with_kevy(|db| {
        db.set_with_ttl(
            key.as_bytes(),
            &serde_json::to_vec(&grant)?,
            Duration::from_secs(SECONDS),
        )?;
        Ok(())
    })?;
    if let Err(status) = log(&admin.id, "audit.access.issued", &grant) {
        with_kevy(|db| {
            db.del(&[key.as_bytes()])?;
            Ok(())
        })?;
        return Err(status);
    }
    Ok((StatusCode::CREATED, Json(grant)))
}

fn load(key: &str) -> Result<Option<Grant>, StatusCode> {
    with_kevy(|db| {
        db.get(key.as_bytes())?
            .map(|bytes| serde_json::from_slice(&bytes).map_err(std::io::Error::from))
            .transpose()
    })
}

pub(crate) async fn revoke(
    Extension(admin): Extension<ManagementAdministrator>,
    headers: HeaderMap,
    Path(id): Path<Uuid>,
) -> Result<StatusCode, StatusCode> {
    let key = key(&headers, id)?;
    if let Some(grant) = load(&key)? {
        log(&admin.id, "audit.access.revoke.requested", &grant)?;
        with_kevy(|db| {
            db.del(&[key.as_bytes()])?;
            Ok(())
        })?;
        log(&admin.id, "audit.access.revoked", &grant)?;
    }
    Ok(StatusCode::NO_CONTENT)
}

pub(crate) async fn authorize(
    state: &WebState,
    headers: &HeaderMap,
    address: &str,
    resource: &Resource,
) -> Result<Grant, StatusCode> {
    let id = headers
        .get("x-mailrs-audit-grant")
        .and_then(|v| v.to_str().ok())
        .and_then(|v| Uuid::parse_str(v).ok())
        .ok_or(StatusCode::FORBIDDEN)?;
    let cookie = read_cookie(headers, SESSION)?;
    let (session, admin) = super::current(&cookie).await?;
    if admin.scope != mailrs_core_api::management::ManagementScope::Instance
        || chrono::Utc::now()
            .timestamp()
            .saturating_sub(session.authenticated_at)
            >= crate::session::confirm::CONFIRM_TTL.as_secs() as i64
    {
        return Err(StatusCode::FORBIDDEN);
    }
    let grant = load(&key(headers, id)?)?.ok_or(StatusCode::FORBIDDEN)?;
    if grant.id != id
        || &grant.resource != resource
        || grant.expires_at <= chrono::Utc::now().timestamp()
    {
        return Err(StatusCode::FORBIDDEN);
    }
    let identity = mailbox_identity(state, address).await?;
    if grant.mailbox != identity.mailbox_id.0.to_string() {
        return Err(StatusCode::FORBIDDEN);
    }
    Ok(grant)
}

pub(crate) fn record_read(actor: &str, grant: &Grant, channel: &str) -> Result<(), StatusCode> {
    let action = match grant.resource {
        Resource::Thread(_) => "audit.read_thread",
        Resource::Raw(_) => "audit.read_raw",
    };
    let detail = serde_json::json!({"grant":grant,"channel":channel}).to_string();
    record_required(actor, action, &grant.mailbox, &detail)
}
