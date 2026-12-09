//! The host-authorized first passkey for an independent administrator.
use std::io;

use axum::{
    Json,
    http::{HeaderMap, StatusCode, header},
};
use base64::{Engine as _, engine::general_purpose::URL_SAFE_NO_PAD};
use mailrs_core_sidestate::installation::enrollment;
use serde::Deserialize;
use serde_json::{Value, json};
use sha2::{Digest, Sha256};
use url::Url;
use webauthn_l3::{CoseAlgorithm, PendingRegistration, RelyingParty, ResidentKey};

use super::management_login::{legacy_passkey, passkeys};

fn configured_origin() -> Result<Url, StatusCode> {
    let configured = std::env::var("MAILRS_ADMIN_ORIGIN")
        .or_else(|_| std::env::var("MAILRS_HOSTNAME").map(|h| format!("https://{h}")))
        .map_err(|_| StatusCode::SERVICE_UNAVAILABLE)?;
    let origin = Url::parse(&configured).map_err(|_| StatusCode::SERVICE_UNAVAILABLE)?;
    if origin.scheme() != "https"
        || origin.domain().is_none()
        || origin.origin().ascii_serialization() != configured
    {
        return Err(StatusCode::SERVICE_UNAVAILABLE);
    }
    Ok(origin)
}

/// The mailbox service advertises the browser console without granting any role.
pub(super) fn console_url() -> Option<String> {
    let mut origin = configured_origin().ok()?;
    origin.set_path("/admin/login");
    Some(origin.into())
}

pub(super) fn relying_party(headers: &HeaderMap) -> Result<RelyingParty, StatusCode> {
    let origin = configured_origin()?;
    let configured = origin.origin().ascii_serialization();
    if headers.get(header::ORIGIN).and_then(|h| h.to_str().ok()) != Some(configured.as_str()) {
        return Err(StatusCode::FORBIDDEN);
    }
    let host = origin.domain().ok_or(StatusCode::SERVICE_UNAVAILABLE)?;
    let mut rp = RelyingParty::new(host, "Mailrs administration", &configured);
    rp.resident_key = ResidentKey::Discouraged;
    rp.algorithms = vec![
        CoseAlgorithm::Es256,
        CoseAlgorithm::Es384,
        CoseAlgorithm::Rs256,
    ];
    Ok(rp)
}

/// The browser reads the options under `publicKey`.
pub(super) fn browser_options(options: &str) -> io::Result<Value> {
    Ok(json!({ "publicKey": serde_json::from_str::<Value>(options)? }))
}

fn status(error: io::Error) -> StatusCode {
    match error.kind() {
        io::ErrorKind::PermissionDenied | io::ErrorKind::NotFound | io::ErrorKind::InvalidInput => {
            StatusCode::FORBIDDEN
        }
        _ => StatusCode::SERVICE_UNAVAILABLE,
    }
}

#[derive(Deserialize)]
pub(crate) struct Start {
    username: String,
    grant: String,
}

pub(crate) async fn start(
    headers: HeaderMap,
    Json(req): Json<Start>,
) -> Result<impl axum::response::IntoResponse, StatusCode> {
    let rp = relying_party(&headers)?;
    let options = tokio::task::spawn_blocking(move || {
        crate::kevy_pool::with_conn(|db| {
            enrollment::begin(db, &req.username, &req.grant, |admin| {
                let user_id = URL_SAFE_NO_PAD
                    .decode(&admin.id)
                    .map_err(io::Error::other)?;
                let (options, pending) = rp
                    .start_registration(&user_id, &admin.username, &admin.username, &[])
                    .map_err(|_| io::Error::other("could not start registration"))?;
                Ok((browser_options(&options)?, pending.to_json().into_bytes()))
            })
        })
    })
    .await
    .map_err(|_| StatusCode::SERVICE_UNAVAILABLE)?
    .map_err(status)?;
    Ok(([(header::CACHE_CONTROL, "no-store")], Json(options)))
}

#[derive(Deserialize)]
pub(crate) struct Finish {
    username: String,
    credential: Value,
}

pub(crate) async fn finish(
    headers: HeaderMap,
    Json(req): Json<Finish>,
) -> Result<StatusCode, StatusCode> {
    let rp = relying_party(&headers)?;
    let credential = serde_json::to_vec(&req.credential).map_err(|_| StatusCode::BAD_REQUEST)?;
    tokio::task::spawn_blocking(move || {
        crate::kevy_pool::with_conn(|db| {
            enrollment::finish(db, &req.username, |db, data, _| {
                let pending = PendingRegistration::from_json(data)
                    .map_err(|_| io::Error::other("unreadable registration state"))?;
                let key = passkeys::register(db, &rp, &credential, &pending)?;
                Ok(serde_json::to_vec(&json!({
                    "kind": "passkey",
                    "enrolled_via": "host_grant",
                    "enrolled_at": chrono::Utc::now().timestamp(),
                    "session_generation": hex::encode(Sha256::digest(data)),
                    "credential": legacy_passkey::to_value(&key)?
                }))?)
            })
        })
    })
    .await
    .map_err(|_| StatusCode::SERVICE_UNAVAILABLE)?
    .map_err(status)?;
    Ok(StatusCode::NO_CONTENT)
}
