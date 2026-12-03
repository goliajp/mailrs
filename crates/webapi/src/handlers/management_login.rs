//! Passkey authentication and the dedicated host-only administrator cookie.
pub(crate) mod audit_access;
pub(crate) mod authenticator;
pub(crate) mod devices;
pub(crate) mod mcp;
mod mcp_ops_params;
pub(crate) mod ownership;
mod passkeys;
pub(crate) mod services;
use passkeys::KeySet;
use std::{io, time::Duration};

pub(crate) use administrators::Administrator as ManagementAdministrator;
use axum::{
    Json,
    http::{HeaderMap, HeaderValue, StatusCode, header},
    response::{IntoResponse, Response},
};
use base64::{Engine, engine::general_purpose::URL_SAFE_NO_PAD};
use kevy_client::{Connection, Reply};
use mailrs_core_api::management::ManagementScope;
use mailrs_core_sidestate::installation::{administrators, login};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use sha2::{Digest, Sha256};
use webauthn_rs::prelude::*;

use super::{auth::cookie_value, management_enrollment::relying_party};
use crate::login_guard::ClientIp;

const FLOW: &str = "__Host-mailrs_admin_flow";
const SESSION: &str = "__Host-mailrs_admin";
const SESSION_SECONDS: u64 = 1800;

fn denied() -> io::Error {
    io::Error::new(io::ErrorKind::PermissionDenied, "authentication refused")
}

async fn store<T: Send + 'static>(
    f: impl FnOnce(&mut Connection) -> io::Result<T> + Send + 'static,
) -> Result<T, StatusCode> {
    tokio::task::spawn_blocking(move || crate::kevy_pool::with_conn(f))
        .await
        .map_err(|_| StatusCode::SERVICE_UNAVAILABLE)?
        .map_err(|e| match e.kind() {
            io::ErrorKind::PermissionDenied
            | io::ErrorKind::NotFound
            | io::ErrorKind::InvalidInput => StatusCode::UNAUTHORIZED,
            io::ErrorKind::AlreadyExists => StatusCode::CONFLICT,
            io::ErrorKind::WouldBlock => StatusCode::TOO_MANY_REQUESTS,
            _ => StatusCode::SERVICE_UNAVAILABLE,
        })
}

fn token() -> io::Result<String> {
    let mut bytes = [0u8; 32];
    getrandom::fill(&mut bytes).map_err(|_| io::Error::other("system randomness unavailable"))?;
    Ok(URL_SAFE_NO_PAD.encode(bytes))
}

fn reference(kind: &str, value: &str) -> String {
    format!(
        "management:v3:{kind}:{}",
        hex::encode(Sha256::digest(value.as_bytes()))
    )
}

fn read_cookie(headers: &HeaderMap, name: &str) -> Result<String, StatusCode> {
    if headers.contains_key(header::AUTHORIZATION) {
        return Err(StatusCode::UNAUTHORIZED);
    }
    cookie_value(headers, name)
        .filter(|s| s.len() == 43)
        .ok_or(StatusCode::UNAUTHORIZED)
}

fn cookie(name: &str, value: &str, seconds: u64) -> HeaderValue {
    HeaderValue::from_str(&format!(
        "{name}={value}; Path=/; Secure; HttpOnly; SameSite=Strict; Max-Age={seconds}"
    ))
    .expect("generated cookie")
}

#[derive(Serialize, Deserialize)]
struct Pending {
    username: String,
    admin_id: String,
    installation_id: String,
    #[serde(default)]
    installation_epoch: Option<String>,
    snapshot: Vec<u8>,
    assertion: PasskeyAuthentication,
}

#[derive(Clone, Serialize, Deserialize)]
pub(crate) struct Session {
    username: String,
    admin_id: String,
    installation_id: String,
    #[serde(default)]
    installation_epoch: Option<String>,
    credential_id: Vec<u8>,
    #[serde(default)]
    generation: Option<String>,
    enrolled_at: i64,
    authenticated_at: i64,
}

#[derive(Deserialize)]
pub(crate) struct Start {
    username: String,
}

fn generation(doc: &Value) -> io::Result<Option<&str>> {
    doc.get("session_generation")
        .map(|v| v.as_str().filter(|s| !s.is_empty()).ok_or_else(denied))
        .transpose()
}

pub(crate) async fn start(
    ip: ClientIp,
    headers: HeaderMap,
    Json(req): Json<Start>,
) -> Result<Response, StatusCode> {
    let rp = relying_party(&headers)?;
    if req.username.len() > 64 {
        return Err(StatusCode::BAD_REQUEST);
    }
    let (options, flow) = store(move |db| {
        let bucket = chrono::Utc::now().timestamp() / 60;
        let source = mailrs_auth_guard::normalize_ip(ip.0);
        let limit = format!("management:v3:login-start:{bucket}:{source}");
        let mut txn = db.multi()?;
        txn.incr(limit.as_bytes())?;
        txn.queue(&[b"EXPIRE", limit.as_bytes(), b"120"])?;
        let mut replies = txn.exec_typed()?;
        let count = replies.next_int()?;
        if replies.next_int()? != 1 {
            return Err(io::Error::other("login limit unavailable"));
        }
        if count > 60 {
            return Err(io::Error::new(
                io::ErrorKind::WouldBlock,
                "too many login requests",
            ));
        }
        // Unknown and unenrolled names also receive a challenge when the owner
        // is enrolled. Finish always resolves the requested name again.
        let (admin, raw) = match login::registered(db, &req.username) {
            Err(error)
                if matches!(
                    error.kind(),
                    io::ErrorKind::NotFound
                        | io::ErrorKind::PermissionDenied
                        | io::ErrorKind::InvalidInput
                ) =>
            {
                let owner = mailrs_core_sidestate::installation::administrators::current_owner(db)?;
                login::registered(db, &owner.username)?
            }
            result => result?,
        };
        let keys = KeySet::read(&raw)?
            .keys
            .into_iter()
            .map(|k| k.credential)
            .collect::<Vec<_>>();
        let (options, assertion) = rp
            .start_passkey_authentication(&keys)
            .map_err(|_| denied())?;
        let flow = token()?;
        let pending = Pending {
            username: req.username,
            installation_epoch: login::session_epoch(db, &admin.installation_id)?,
            installation_id: admin.installation_id,
            admin_id: admin.id,
            snapshot: Sha256::digest(raw).to_vec(),
            assertion,
        };
        db.set_with_ttl(
            reference("login-flow", &flow).as_bytes(),
            &serde_json::to_vec(&pending)?,
            Duration::from_secs(120),
        )?;
        Ok((options, flow))
    })
    .await?;
    Ok((
        [
            (header::SET_COOKIE, cookie(FLOW, &flow, 120)),
            (header::CACHE_CONTROL, HeaderValue::from_static("no-store")),
        ],
        Json(options),
    )
        .into_response())
}

#[derive(Deserialize)]
pub(crate) struct Assertion {
    #[serde(flatten)]
    credential: PublicKeyCredential,
    verification_code: Option<String>,
}

pub(crate) async fn finish(
    headers: HeaderMap,
    Json(assertion): Json<Assertion>,
) -> Result<Response, StatusCode> {
    let rp = relying_party(&headers)?;
    let flow = read_cookie(&headers, FLOW)?;
    let session = store(move |db| {
        let flow_key = reference("login-flow", &flow);
        let data = take(db, &flow_key)?.ok_or_else(denied)?;
        let pending: Pending = serde_json::from_slice(&data)?;
        let (admin, raw) = login::registered(db, &pending.username)?;
        if !admin.username.eq_ignore_ascii_case(&pending.username)
            || admin.id != pending.admin_id
            || admin.installation_id != pending.installation_id
            || login::session_epoch(db, &admin.installation_id)? != pending.installation_epoch
        {
            return Err(denied());
        }
        let mut factors = KeySet::read(&raw)?;
        let result = rp
            .finish_passkey_authentication(&assertion.credential, &pending.assertion)
            .map_err(|_| denied())?;
        let selected = factors
            .keys
            .iter_mut()
            .find(|key| key.credential.cred_id() == result.cred_id())
            .ok_or_else(denied)?;
        if !result.user_verified() || selected.credential.update_credential(&result).is_none() {
            return Err(denied());
        }
        let enrolled_at = selected.enrolled_at;
        let method = authenticator::verify(
            db,
            &admin,
            &mut factors.document,
            assertion.verification_code.as_deref(),
        )?;
        login::update_factor(db, &admin, &pending.snapshot, &factors.encode()?)?;
        let record = Session {
            username: admin.username,
            admin_id: admin.id,
            installation_epoch: pending.installation_epoch,
            installation_id: admin.installation_id,
            credential_id: result.cred_id().to_vec(),
            generation: generation(&factors.document)?.map(str::to_owned),
            enrolled_at,
            authenticated_at: chrono::Utc::now().timestamp(),
        };
        let session = token()?;
        db.set_with_ttl(
            reference("session", &session).as_bytes(),
            &serde_json::to_vec(&record)?,
            Duration::from_secs(SESSION_SECONDS),
        )?;
        mailrs_core_sidestate::families::audit::append(
            db,
            &record.admin_id,
            "management.session.create",
            &record.installation_id,
            method,
            record.authenticated_at,
        )?;
        Ok(session)
    })
    .await?;
    Ok((
        [
            (header::SET_COOKIE, cookie(FLOW, "", 0)),
            (
                header::SET_COOKIE,
                cookie(SESSION, &session, SESSION_SECONDS),
            ),
            (header::CACHE_CONTROL, HeaderValue::from_static("no-store")),
        ],
        StatusCode::NO_CONTENT,
    )
        .into_response())
}

fn take(db: &mut Connection, key: &str) -> io::Result<Option<Vec<u8>>> {
    let reply = db.pipeline(|p| {
        p.cmd(&[b"GETDEL", key.as_bytes()]);
    })?;
    match reply.into_iter().next() {
        Some(Reply::Bulk(data)) => Ok(Some(data)),
        Some(Reply::Nil) => Ok(None),
        _ => Err(io::Error::other(
            "could not consume the management credential",
        )),
    }
}

fn csrf(session: &str) -> String {
    hex::encode(Sha256::digest(format!("management:v3:csrf:{session}")))
}

async fn current(token: &str) -> Result<(Session, ManagementAdministrator), StatusCode> {
    let key = reference("session", token);
    store(move |db| {
        let raw = db.get(key.as_bytes())?.ok_or_else(denied)?;
        let session: Session = serde_json::from_slice(&raw)?;
        // Enforce the absolute lifetime even when a restored record has lost its TTL.
        let age = chrono::Utc::now()
            .timestamp()
            .saturating_sub(session.authenticated_at);
        if !(0..SESSION_SECONDS as i64).contains(&age) {
            return Err(denied());
        }
        let (admin, raw) = login::registered(db, &session.username)?;
        let factors = KeySet::read(&raw)?;
        if admin.installation_id != session.installation_id
            || login::session_epoch(db, &admin.installation_id)? != session.installation_epoch
            || admin.id != session.admin_id
            || !factors.keys.iter().any(|key| {
                key.credential.cred_id().as_slice() == session.credential_id
                    && key.enrolled_at == session.enrolled_at
            })
            || generation(&factors.document)? != session.generation.as_deref()
        {
            return Err(denied());
        }
        Ok((session, admin))
    })
    .await
}

/// The live SMTP trace spans all domains. Retain the opaque cookie so that
/// an open connection can recheck the same session after the handshake.
pub(super) struct TraceSession(String);

impl TraceSession {
    pub(super) async fn authorize(headers: &HeaderMap) -> Result<Self, StatusCode> {
        let session = Self(read_cookie(headers, SESSION)?);
        relying_party(headers)?;
        session.check().await?;
        Ok(session)
    }

    pub(super) async fn check(&self) -> Result<(), StatusCode> {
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

#[derive(Deserialize)]
pub(crate) struct Delegate {
    username: String,
    domains: std::collections::BTreeSet<String>,
}

pub(crate) async fn add_delegated_administrator(
    axum::extract::State(state): axum::extract::State<std::sync::Arc<crate::WebState>>,
    axum::Extension(actor): axum::Extension<ManagementAdministrator>,
    Json(req): Json<Delegate>,
) -> Result<Response, StatusCode> {
    let (username, domains) = hosted_delegation(&state, req).await?;
    if domains.is_empty() {
        return Err(StatusCode::UNPROCESSABLE_ENTITY);
    }
    let output = store(move |db| {
        let grant = token()?;
        let admin = administrators::create_delegated(db, &username, domains, &actor.id, &grant)?;
        Ok(json!({"administrator": admin, "enrollment_grant": grant, "expires_in": 600}))
    })
    .await?;
    Ok((StatusCode::CREATED, Json(output)).into_response())
}

async fn hosted_delegation(
    state: &crate::WebState,
    req: Delegate,
) -> Result<(String, std::collections::BTreeSet<String>), StatusCode> {
    let username = mailrs_core_sidestate::installation::normalize_username(&req.username)
        .map_err(|_| StatusCode::BAD_REQUEST)?;
    let domains: std::collections::BTreeSet<_> = req
        .domains
        .into_iter()
        .map(|d| d.to_ascii_lowercase())
        .collect();
    if domains.is_empty() {
        return Ok((username, domains));
    }
    let directory = state
        .core
        .list_domains()
        .await
        .map_err(|_| StatusCode::SERVICE_UNAVAILABLE)?;
    if !domains.iter().all(|name| {
        directory
            .items
            .iter()
            .any(|d| d.name.eq_ignore_ascii_case(name))
    }) {
        return Err(StatusCode::UNPROCESSABLE_ENTITY);
    }
    Ok((username, domains))
}

#[derive(Deserialize)]
pub(crate) struct SetDomains {
    #[serde(flatten)]
    delegation: Delegate,
    revision: u64,
}

pub(crate) async fn set_delegated_domains(
    axum::extract::State(state): axum::extract::State<std::sync::Arc<crate::WebState>>,
    axum::Extension(actor): axum::Extension<ManagementAdministrator>,
    axum::extract::Path(id): axum::extract::Path<String>,
    Json(req): Json<SetDomains>,
) -> Result<Json<ManagementAdministrator>, StatusCode> {
    let (username, domains) = hosted_delegation(&state, req.delegation).await?;
    let admin = store(move |db| {
        administrators::set_domains(db, &username, &id, req.revision, domains, &actor.id)
    })
    .await?;
    Ok(Json(admin))
}

pub(crate) async fn list_administrators() -> Result<Json<Value>, StatusCode> {
    store(|db| {
        let items = administrators::list(db)?;
        let status = mailrs_core_sidestate::installation::recovery::status(db)?;
        Ok(Json(json!({ "items": items, "recovery_kit": {
            "generation": status["generation"], "remaining": status["remaining"]
        }})))
    })
    .await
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
