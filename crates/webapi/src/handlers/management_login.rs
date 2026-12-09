//! Passkey authentication and the dedicated host-only administrator cookie.
pub(crate) mod audit_access;
pub(crate) mod authenticator;
mod delegation;
pub(crate) mod devices;
mod gate;
pub(crate) mod mcp;
mod mcp_ops_params;
pub(crate) mod ownership;
mod passkeys;
pub(crate) mod services;
mod sign_in;
use passkeys::KeySet;
use std::{io, time::Duration};

pub(crate) use administrators::Administrator as ManagementAdministrator;
use axum::{
    Json,
    http::{HeaderMap, HeaderValue, StatusCode, header},
    response::{IntoResponse, Response},
};
use base64::{Engine, engine::general_purpose::URL_SAFE_NO_PAD};
pub(crate) use delegation::{
    add_delegated_administrator, list_administrators, set_delegated_domains,
};
pub(super) use gate::TraceSession;
pub(crate) use gate::{
    RecentManagement, instance_only, logout, management_gate, me, revoke_sessions,
};
use kevy_client::{Connection, Reply};
use mailrs_core_sidestate::installation::{administrators, login};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use sha2::{Digest, Sha256};
pub(crate) use sign_in::{finish, start};
use webauthn_rs::prelude::*;

use super::{auth::cookie_value, management_enrollment::relying_party};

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

fn generation(doc: &Value) -> io::Result<Option<&str>> {
    doc.get("session_generation")
        .map(|v| v.as_str().filter(|s| !s.is_empty()).ok_or_else(denied))
        .transpose()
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
