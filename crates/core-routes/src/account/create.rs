//! Making an account, or importing one with its identity.

use std::sync::Arc;

use axum::Json;
use axum::extract::{Query, State};
use axum::http::StatusCode;
use axum::response::{IntoResponse, Response};
use mailrs_core_api::method::admin as adm;
use mailrs_core_sidestate::families::account_purge::{maildir, pending};
use mailrs_core_sidestate::families::{audit, quota_limits};

use super::{failed, now, on_net};
use crate::store::{AccountStore, NewAccount};

fn hash_of(initial: adm::InitialPassword<'_>) -> Option<String> {
    use argon2::{Argon2, PasswordHasher};
    match initial {
        adm::InitialPassword::Hash(h) => Some(h.to_string()),
        adm::InitialPassword::Plain(plain) => Argon2::default()
            .hash_password(plain.as_bytes())
            .ok()
            .map(|h| h.to_string()),
    }
}

/// POST /v1/admin/accounts — a new account. An address that has one is a
/// 409: creating over it would reset its quota and recovery email, and
/// passwords have their own route. So is one whose deleted account waits
/// for its purge, which an account made now would be handed.
pub async fn add_account<S: AccountStore>(
    State(state): State<Arc<S>>,
    Query(by): Query<adm::ActorQuery>,
    Json(req): Json<adm::AddAccountRequest>,
) -> Response {
    create_account(&state, by, req, adm::AccountIdentity::generate(), true).await
}

pub async fn import_account<S: AccountStore>(
    State(state): State<Arc<S>>,
    Json(req): Json<adm::ImportAccount>,
) -> Response {
    if maildir::address_parts(&req.address).is_err() {
        return StatusCode::BAD_REQUEST.into_response();
    }
    if !req.password_hash.is_empty()
        && (!req.password_hash.starts_with("$argon2")
            || argon2::PasswordHash::new(&req.password_hash).is_err())
    {
        return StatusCode::BAD_REQUEST.into_response();
    }
    match state.receive_only(&req.address).await {
        Ok(true) => return StatusCode::CONFLICT.into_response(),
        Err(e) => return failed(e, &req.address),
        Ok(false) => {}
    }
    match state.account(&req.address).await {
        Ok(Some(_)) => match state
            .import_password(&req.address, req.identity, req.active, &req.password_hash)
            .await
        {
            Ok(true) => StatusCode::NO_CONTENT.into_response(),
            Ok(false) => StatusCode::CONFLICT.into_response(),
            Err(e) => failed(e, &req.address),
        },
        Err(e) => failed(e, &req.address),
        Ok(None) => {
            // A restored directory may predate the reverse identity index.
            match state.migration_accounts().await {
                Err(e) => return failed(e, &req.address),
                Ok(rows)
                    if rows.iter().any(|row| {
                        row.identity.is_some_and(|id| {
                            id.principal_id == req.identity.principal_id
                                || id.mailbox_id == req.identity.mailbox_id
                        })
                    }) =>
                {
                    return StatusCode::CONFLICT.into_response();
                }
                Ok(_) => {}
            }
            create_account(
                &state,
                adm::ActorQuery {
                    actor: Some("core-sync".into()),
                },
                adm::AddAccountRequest {
                    address: req.address,
                    display_name: req.display_name,
                    password: String::new(),
                    password_hash: Some(req.password_hash),
                },
                req.identity,
                req.active,
            )
            .await
        }
    }
}

async fn create_account<S: AccountStore>(
    state: &Arc<S>,
    by: adm::ActorQuery,
    req: adm::AddAccountRequest,
    identity: adm::AccountIdentity,
    active: bool,
) -> Response {
    let Ok((_, domain)) = maildir::address_parts(&req.address) else {
        return StatusCode::BAD_REQUEST.into_response();
    };
    let Some(initial) = req.initial_password() else {
        return StatusCode::BAD_REQUEST.into_response();
    };
    match state.receive_only(&req.address).await {
        Ok(true) => return StatusCode::CONFLICT.into_response(),
        Err(e) => return failed(e, &req.address),
        Ok(false) => {}
    }
    match state.exists(&req.address).await {
        Ok(false) => {}
        Ok(true) => return StatusCode::CONFLICT.into_response(),
        Err(e) => return failed(e, &req.address),
    }
    match on_net(state.as_ref(), |c| pending::deleted_at(c, &req.address)) {
        Ok(Some(Some(_))) => {
            tracing::warn!(address = %req.address, "address pending purge; refused");
            return StatusCode::CONFLICT.into_response();
        }
        Ok(_) => {}
        Err(code) => return code.into_response(),
    }
    let Some(hash) = hash_of(initial) else {
        return StatusCode::INTERNAL_SERVER_ERROR.into_response();
    };
    // the receiver reads the limit from the shared store
    if let Err(code) = on_net(state.as_ref(), |c| {
        quota_limits::give_default(c, &req.address)
    }) {
        return code.into_response();
    }
    let at = now();
    let new = NewAccount {
        active,
        identity,
        address: &req.address,
        domain,
        display_name: &req.display_name,
        password_hash: &hash,
        created_at: at,
        quota_bytes: adm::DEFAULT_QUOTA_BYTES,
    };
    match state.insert_account(&new).await {
        Ok(true) => {}
        Ok(false) => return StatusCode::CONFLICT.into_response(),
        Err(e) => return failed(e, &req.address),
    }
    audit::record_by_core(
        state.as_ref(),
        by.actor(),
        audit::ACCOUNT_CREATE,
        &req.address,
        "",
        at,
    );
    StatusCode::NO_CONTENT.into_response()
}
