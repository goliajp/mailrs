//! The signed-in mailbox owner's consents for installation service identities.
use crate::session::{MailboxBinding, confirm::Confirmed};
use axum::{Extension, Json, extract::Path, http::StatusCode};
use mailrs_core_sidestate::installation::service_grants::{self as grants, Action, Grant};
use serde::Deserialize;
use serde_json::{Value, json};
use std::io;
use uuid::Uuid;

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Consent {
    service_id: Uuid,
    actions: Vec<Action>,
    #[serde(default)]
    send_as: Vec<String>,
    expires_at: i64,
}

async fn store<T: Send + 'static>(
    f: impl FnOnce(&mut kevy_client::Connection) -> io::Result<T> + Send + 'static,
) -> Result<T, StatusCode> {
    tokio::task::spawn_blocking(move || crate::kevy_pool::with_conn(f))
        .await
        .map_err(|_| StatusCode::SERVICE_UNAVAILABLE)?
        .map_err(|err| match err.kind() {
            io::ErrorKind::PermissionDenied => StatusCode::FORBIDDEN,
            io::ErrorKind::NotFound => StatusCode::NOT_FOUND,
            io::ErrorKind::AlreadyExists => StatusCode::CONFLICT,
            io::ErrorKind::InvalidInput => StatusCode::UNPROCESSABLE_ENTITY,
            _ => StatusCode::SERVICE_UNAVAILABLE,
        })
}

fn public((row, status): (Grant, grants::Status)) -> Value {
    json!({"status":status,"service_name":row.service_name,"credential_id":row.credential_id(),"id":row.id,"service_id":row.service_id,"owner":row.owner,"actions":row.actions,"send_as":row.send_as,
        "created_at":row.created_at,"expires_at":row.expires_at,"revoked_at":row.revoked_at})
}

pub async fn list(
    Extension(binding): Extension<MailboxBinding>,
) -> Result<Json<Value>, StatusCode> {
    let owner = binding.0.ok_or(StatusCode::CONFLICT)?;
    let rows = store(move |db| grants::list(db, owner)).await?;
    Ok(Json(
        json!({"items":rows.into_iter().map(public).collect::<Vec<_>>()}),
    ))
}

pub async fn consent(
    _: Confirmed,
    axum::extract::State(state): axum::extract::State<std::sync::Arc<crate::WebState>>,
    Extension(crate::handlers::conversations::AuthedUser(address)): Extension<
        crate::handlers::conversations::AuthedUser,
    >,
    Extension(binding): Extension<MailboxBinding>,
    Path(id): Path<Uuid>,
    Json(body): Json<Consent>,
) -> Result<(StatusCode, Json<Value>), StatusCode> {
    let owner = binding.0.ok_or(StatusCode::CONFLICT)?;
    if id.get_version_num() != 4 || id.get_variant() != uuid::Variant::RFC4122 {
        return Err(StatusCode::UNPROCESSABLE_ENTITY);
    }
    let requested = mailrs_core_sidestate::families::send_as::normalize_grants(&body.send_as)
        .map_err(|_| StatusCode::UNPROCESSABLE_ENTITY)?;
    let send_as: Vec<_> = requested.iter().map(|s| s.to_ascii_lowercase()).collect();
    if !send_as.is_empty() {
        if !body.actions.contains(&Action::SendMail) {
            return Err(StatusCode::UNPROCESSABLE_ENTITY);
        }
        let allowed = state
            .core
            .get_send_as(&address)
            .await
            .map_err(crate::handlers::admin::map_err)?;
        if send_as.iter().any(|sender| {
            !allowed
                .send_as
                .iter()
                .any(|s| s.eq_ignore_ascii_case(sender))
        }) {
            return Err(StatusCode::FORBIDDEN);
        }
    }
    let (row, created) = store(move |db| {
        grants::consent(
            db,
            owner,
            &id.to_string(),
            &body.service_id.to_string(),
            body.actions,
            send_as,
            body.expires_at,
        )
    })
    .await?;
    Ok((
        if created {
            StatusCode::CREATED
        } else {
            StatusCode::OK
        },
        Json(public((row, grants::Status::Active))),
    ))
}

pub async fn revoke(
    Extension(binding): Extension<MailboxBinding>,
    Path(id): Path<Uuid>,
) -> Result<StatusCode, StatusCode> {
    let owner = binding.0.ok_or(StatusCode::CONFLICT)?;
    store(move |db| grants::revoke(db, owner, &id.to_string())).await?;
    Ok(StatusCode::NO_CONTENT)
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Rotate {
    previous_credential_id: Option<String>,
}

pub async fn rotate(
    _: Confirmed,
    Extension(binding): Extension<MailboxBinding>,
    Extension(crate::handlers::conversations::AuthedUser(address)): Extension<
        crate::handlers::conversations::AuthedUser,
    >,
    Path(id): Path<Uuid>,
    Json(body): Json<Rotate>,
) -> Result<impl axum::response::IntoResponse, StatusCode> {
    let owner = binding.0.ok_or(StatusCode::CONFLICT)?;
    let (id, secret) = store(move |db| {
        grants::credentials::rotate(
            db,
            owner,
            &address,
            &id.to_string(),
            body.previous_credential_id.as_deref(),
        )
    })
    .await?;
    Ok((
        [(axum::http::header::CACHE_CONTROL, "no-store")],
        Json(json!({"credential_id":id,"secret":secret})),
    ))
}
