//! The host-authorized first passkey for an independent administrator.
use std::io;

use axum::{
    Json,
    http::{HeaderMap, StatusCode, header},
};
use base64::{Engine as _, engine::general_purpose::URL_SAFE_NO_PAD};
use mailrs_core_sidestate::installation::enrollment;
use serde::Deserialize;
use sha2::{Digest, Sha256};
use webauthn_rs::prelude::*;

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

pub(super) fn relying_party(headers: &HeaderMap) -> Result<Webauthn, StatusCode> {
    let origin = configured_origin()?;
    let configured = origin.origin().ascii_serialization();
    if headers.get(header::ORIGIN).and_then(|h| h.to_str().ok()) != Some(configured.as_str()) {
        return Err(StatusCode::FORBIDDEN);
    }
    let host = origin.domain().ok_or(StatusCode::SERVICE_UNAVAILABLE)?;
    WebauthnBuilder::new(host, &origin)
        .and_then(|builder| builder.rp_name("Mailrs administration").build())
        .map_err(|_| StatusCode::SERVICE_UNAVAILABLE)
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
                let bytes = URL_SAFE_NO_PAD
                    .decode(&admin.id)
                    .map_err(io::Error::other)?;
                let id = Uuid::from_slice(&bytes).map_err(io::Error::other)?;
                let (options, state) = rp
                    .start_passkey_registration(id, &admin.username, &admin.username, None)
                    .map_err(|_| io::Error::other("could not start registration"))?;
                Ok((options, serde_json::to_vec(&state)?))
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
    credential: RegisterPublicKeyCredential,
}

pub(crate) async fn finish(
    headers: HeaderMap,
    Json(req): Json<Finish>,
) -> Result<StatusCode, StatusCode> {
    let rp = relying_party(&headers)?;
    tokio::task::spawn_blocking(move || {
        crate::kevy_pool::with_conn(|db| {
            enrollment::finish(db, &req.username, |data, _| {
                let state: PasskeyRegistration = serde_json::from_slice(data)?;
                let key = rp
                    .finish_passkey_registration(&req.credential, &state)
                    .map_err(|_| {
                        io::Error::new(io::ErrorKind::PermissionDenied, "registration refused")
                    })?;
                Ok(serde_json::to_vec(&serde_json::json!({
                    "kind": "passkey",
                    "enrolled_via": "host_grant",
                    "enrolled_at": chrono::Utc::now().timestamp(),
                    "session_generation": hex::encode(Sha256::digest(data)),
                    "credential": key
                }))?)
            })
        })
    })
    .await
    .map_err(|_| StatusCode::SERVICE_UNAVAILABLE)?
    .map_err(status)?;
    Ok(StatusCode::NO_CONTENT)
}
