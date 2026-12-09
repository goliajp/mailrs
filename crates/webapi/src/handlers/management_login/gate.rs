//! What a signed-in administrator's cookie admits, and how it ends.

use axum::{
    Json,
    http::{HeaderMap, HeaderValue, StatusCode, header},
    response::{IntoResponse, Response},
};
use mailrs_core_api::management::ManagementScope;
use mailrs_core_sidestate::installation::login;
use serde_json::json;

use super::{
    ManagementAdministrator, SESSION, Session, cookie, csrf, current, read_cookie, reference,
    store, take,
};
use crate::handlers::management_enrollment::relying_party;

/// The live SMTP trace spans all domains. Retain the opaque cookie so that
/// an open connection can recheck the same session after the handshake.
pub(in crate::handlers) struct TraceSession(String);

impl TraceSession {
    pub(in crate::handlers) async fn authorize(headers: &HeaderMap) -> Result<Self, StatusCode> {
        let session = Self(read_cookie(headers, SESSION)?);
        relying_party(headers)?;
        session.check().await?;
        Ok(session)
    }

    pub(in crate::handlers) async fn check(&self) -> Result<(), StatusCode> {
        let (_, admin) = current(&self.0).await?;
        if admin.scope != ManagementScope::Instance {
            return Err(StatusCode::FORBIDDEN);
        }
        Ok(())
    }
}

/// Proof of recent passkey authentication for sensitive read operations.
#[derive(Clone, Copy)]
pub(crate) struct RecentManagement;

impl<S: Send + Sync> axum::extract::FromRequestParts<S> for RecentManagement {
    type Rejection = Response;
    async fn from_request_parts(
        parts: &mut axum::http::request::Parts,
        _: &S,
    ) -> Result<Self, Response> {
        parts
            .extensions
            .get::<Self>()
            .copied()
            .ok_or_else(reauthentication_required)
    }
}

fn reauthentication_required() -> Response {
    (
        StatusCode::FORBIDDEN,
        Json(json!({"error":"management_reauthentication_required"})),
    )
        .into_response()
}

pub(crate) async fn management_gate(
    mut req: axum::extract::Request,
    next: axum::middleware::Next,
) -> Result<Response, StatusCode> {
    let token = read_cookie(req.headers(), SESSION)?;
    let (session, admin) = current(&token).await?;
    let recent = chrono::Utc::now()
        .timestamp()
        .saturating_sub(session.authenticated_at)
        < crate::session::confirm::CONFIRM_TTL.as_secs() as i64;
    if recent {
        req.extensions_mut().insert(RecentManagement);
    }
    if !req.method().is_safe() {
        relying_party(req.headers())?;
        if req
            .headers()
            .get("x-mailrs-admin-csrf")
            .and_then(|h| h.to_str().ok())
            != Some(&csrf(&token))
        {
            return Err(StatusCode::FORBIDDEN);
        }
        if !recent {
            return Ok(reauthentication_required());
        }
    }
    req.extensions_mut().insert(session);
    req.extensions_mut().insert(admin);
    let mut response = next.run(req).await;
    response
        .headers_mut()
        .insert(header::CACHE_CONTROL, HeaderValue::from_static("no-store"));
    Ok(response)
}

pub(crate) async fn instance_only(
    axum::Extension(admin): axum::Extension<ManagementAdministrator>,
    req: axum::extract::Request,
    next: axum::middleware::Next,
) -> Result<Response, StatusCode> {
    if admin.scope != ManagementScope::Instance {
        return Err(StatusCode::FORBIDDEN);
    }
    Ok(next.run(req).await)
}

pub(crate) async fn me(headers: HeaderMap) -> Result<Response, StatusCode> {
    let token = read_cookie(&headers, SESSION)?;
    let (session, admin) = current(&token).await?;
    let info = json!({"username":session.username,"id":session.admin_id,"authenticated_at":session.authenticated_at,"csrf_token":csrf(&token),"scope":admin.scope});
    Ok(([(header::CACHE_CONTROL, "no-store")], Json(info)).into_response())
}

pub(crate) async fn revoke_sessions(
    axum::Extension(admin): axum::Extension<ManagementAdministrator>,
) -> Result<Response, StatusCode> {
    store(move |db| login::revoke_own_sessions(db, &admin.username, &admin.id)).await?;
    Ok((
        [(header::SET_COOKIE, cookie(SESSION, "", 0))],
        StatusCode::NO_CONTENT,
    )
        .into_response())
}

pub(crate) async fn logout(headers: HeaderMap) -> Result<Response, StatusCode> {
    relying_party(&headers)?;
    let token = read_cookie(&headers, SESSION)?;
    if headers
        .get("x-mailrs-admin-csrf")
        .and_then(|h| h.to_str().ok())
        != Some(&csrf(&token))
    {
        return Err(StatusCode::FORBIDDEN);
    }
    store(move |db| {
        if let Some(data) = take(db, &reference("session", &token))? {
            let session: Session = serde_json::from_slice(&data)?;
            mailrs_core_sidestate::families::audit::append(
                db,
                &session.admin_id,
                "management.session.end",
                &session.installation_id,
                "sign-out",
                chrono::Utc::now().timestamp(),
            )?;
        }
        Ok(())
    })
    .await?;
    Ok((
        [
            (header::SET_COOKIE, cookie(SESSION, "", 0)),
            (header::CACHE_CONTROL, HeaderValue::from_static("no-store")),
        ],
        StatusCode::NO_CONTENT,
    )
        .into_response())
}
