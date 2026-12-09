//! Changing an existing account: name, profile, quota, recovery email, password.

use std::sync::Arc;

use axum::Json;
use axum::extract::{Path, State};
use axum::http::StatusCode;
use axum::response::{IntoResponse, Response};
use mailrs_core_api::method::admin as adm;
use mailrs_core_sidestate::families::quota_limits;

use super::{failed, now, on_net};
use crate::store::{AccountPatch, AccountStore};

async fn patch<S: AccountStore>(state: &S, address: &str, p: AccountPatch<'_>) -> Response {
    match state.patch_account(address, p).await {
        Ok(true) => StatusCode::NO_CONTENT.into_response(),
        Ok(false) => StatusCode::NOT_FOUND.into_response(),
        Err(e) => failed(e, address),
    }
}

/// PUT /v1/admin/accounts/{address} — the display name.
pub async fn update_account<S: AccountStore>(
    State(state): State<Arc<S>>,
    Path(address): Path<String>,
    Json(req): Json<adm::UpdateAccountRequest>,
) -> Response {
    patch(
        &*state,
        &address,
        AccountPatch::DisplayName(&req.display_name),
    )
    .await
}

/// Apply the profile fields in one storage operation on both backends.
pub async fn set_profile<S: AccountStore>(
    State(state): State<Arc<S>>,
    Path(address): Path<String>,
    Json(req): Json<adm::AccountProfilePatch>,
) -> Response {
    let address = address.to_ascii_lowercase();
    match state.receive_only(&address).await {
        Ok(true) => StatusCode::NOT_FOUND.into_response(),
        Err(e) => failed(e, &address),
        Ok(false) => patch(&*state, &address, AccountPatch::Profile(&req)).await,
    }
}

// Resolve an actual mailbox before reading or writing shared quota state.
async fn mailbox_quota<S: AccountStore>(
    state: &S,
    address: &str,
) -> Result<adm::GetQuotaResponse, Response> {
    match state.receive_only(address).await {
        Ok(true) => return Err(StatusCode::NOT_FOUND.into_response()),
        Err(e) => return Err(failed(e, address)),
        Ok(false) => {}
    }
    match state.account(address).await {
        Ok(Some(a)) => Ok(adm::GetQuotaResponse {
            quota_bytes: a.public.quota_bytes,
        }),
        Ok(None) => Err(StatusCode::NOT_FOUND.into_response()),
        Err(e) => Err(failed(e, address)),
    }
}

pub async fn get_quota<S: AccountStore>(
    State(state): State<Arc<S>>,
    Path(address): Path<String>,
) -> Response {
    match mailbox_quota(&*state, &address.to_ascii_lowercase()).await {
        Ok(quota) => Json(quota).into_response(),
        Err(response) => response,
    }
}

/// Update the limit enforced by the receiver and the quota displayed by the directory.
pub async fn set_quota<S: AccountStore>(
    State(state): State<Arc<S>>,
    Path(address): Path<String>,
    Json(req): Json<adm::SetQuotaRequest>,
) -> Response {
    if req.quota_bytes < -1 {
        return StatusCode::UNPROCESSABLE_ENTITY.into_response();
    }
    let address = address.to_ascii_lowercase();
    if let Err(response) = mailbox_quota(&*state, &address).await {
        return response;
    }
    if let Err(code) = on_net(&*state, |c| {
        quota_limits::set_limit(c, &address, req.quota_bytes)
    }) {
        return code.into_response();
    }
    patch(&*state, &address, AccountPatch::Quota(req.quota_bytes)).await
}

/// POST /v1/admin/accounts/{address}/recovery-email
pub async fn set_recovery_email<S: AccountStore>(
    State(state): State<Arc<S>>,
    Path(address): Path<String>,
    Json(req): Json<adm::UpdateRecoveryEmailRequest>,
) -> Response {
    patch(
        &*state,
        &address,
        AccountPatch::RecoveryEmail(&req.recovery_email),
    )
    .await
}

/// POST /v1/admin/accounts/{address}/password — the hash only. Called
/// directly on the host it signs no session out and revokes no agent key,
/// and the answer says so; after a compromise use webapi's reset instead.
pub async fn set_password<S: AccountStore>(
    State(state): State<Arc<S>>,
    Path(address): Path<String>,
    Json(req): Json<adm::SetPasswordRequest>,
) -> Response {
    let done = patch(
        &*state,
        &address,
        AccountPatch::PasswordHash(&req.password_hash),
    )
    .await;
    if done.status() != StatusCode::NO_CONTENT {
        return done;
    }
    Json(adm::SetPasswordResponse::NOTHING_REVOKED).into_response()
}

/// POST /v1/admin/accounts/{address}/password:clear — recording who and
/// when; 404 for no account.
pub async fn clear_password<S: AccountStore>(
    State(state): State<Arc<S>>,
    Path(address): Path<String>,
    Json(req): Json<adm::ClearPasswordRequest>,
) -> Response {
    let p = AccountPatch::ClearPassword {
        by: &req.by,
        at: now(),
    };
    patch(&*state, &address, p).await
}
