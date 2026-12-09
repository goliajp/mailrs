//! Making accounts and changing their settings.

use std::sync::Arc;

use axum::Json;
use axum::extract::{Path, Query, State};
use axum::http::StatusCode;
use axum::response::{IntoResponse, Response};
use mailrs_core_api::method::admin as adm;
use mailrs_core_sidestate::families::account_purge::maildir;

use crate::store::{AccountStore, StoreError};

mod create;
mod removal;
mod settings;

pub use create::{add_account, import_account};
pub use removal::{remove_account, restore_account};
pub use settings::{
    clear_password, get_quota, set_password, set_profile, set_quota, set_recovery_email,
    update_account,
};

fn now() -> i64 {
    chrono::Utc::now().timestamp()
}

fn failed(e: StoreError, address: &str) -> Response {
    tracing::error!(error = %e, %address, "account store failed");
    StatusCode::INTERNAL_SERVER_ERROR.into_response()
}

/// Run `f` on the shared store. Without one configured (tests, a degraded
/// deploy) nothing runs; one configured but unreachable is a 503, so no
/// account is made without a limit.
fn on_net<S: AccountStore, T>(
    state: &S,
    f: impl FnOnce(&mut kevy_client::Connection) -> std::io::Result<T>,
) -> Result<Option<T>, StatusCode> {
    if !state.net_configured() {
        return Ok(None);
    }
    let mut c = state.net_conn().ok_or(StatusCode::SERVICE_UNAVAILABLE)?;
    f(&mut c).map(Some).map_err(|e| {
        tracing::warn!(error = %e, "shared store failed");
        StatusCode::SERVICE_UNAVAILABLE
    })
}

#[derive(serde::Deserialize)]
pub struct CredentialQuery {
    #[serde(default)]
    status_only: bool,
    #[serde(default)]
    include_identity: bool,
}

/// GET /v1/admin/accounts/{address}/credentials — sign-in and principal checks.
pub async fn account_with_hash<S: AccountStore>(
    State(state): State<Arc<S>>,
    Path(address): Path<String>,
    Query(query): Query<CredentialQuery>,
) -> Response {
    match state.receive_only(&address).await {
        Ok(true) => return StatusCode::FORBIDDEN.into_response(),
        Err(e) => return failed(e, &address),
        Ok(false) => {}
    }
    match state.account(&address).await {
        Ok(Some(a)) if query.status_only && query.include_identity => Json(adm::LoginPrincipal {
            active: a.public.active,
            identity: a.public.identity,
        })
        .into_response(),
        Ok(Some(a)) if query.status_only => Json(a.public.active).into_response(),
        Ok(Some(a)) => Json(a).into_response(),
        Ok(None) => StatusCode::NOT_FOUND.into_response(),
        Err(e) => failed(e, &address),
    }
}

/// GET /v1/admin/accounts
pub async fn list_accounts<S: AccountStore>(
    State(state): State<Arc<S>>,
    Query(query): Query<adm::InventoryQuery>,
) -> Response {
    if query.migration_inventory {
        return match state.migration_accounts().await {
            Ok(accounts) => Json(adm::MigrationInventory { accounts }).into_response(),
            Err(error) => failed(error, ""),
        };
    }
    match state.accounts().await {
        Ok(items) => Json(adm::AccountListResponse { items }).into_response(),
        Err(e) => failed(e, ""),
    }
}

/// Explicit V3 upgrade operation, reachable only on the authenticated core RPC.
pub async fn ensure_identity<S: AccountStore>(
    State(state): State<Arc<S>>,
    Path(address): Path<String>,
) -> Response {
    if maildir::address_parts(&address).is_err() {
        return StatusCode::BAD_REQUEST.into_response();
    }
    match state.receive_only(&address).await {
        Ok(true) => return StatusCode::CONFLICT.into_response(),
        Err(e) => return failed(e, &address),
        Ok(false) => {}
    }
    match state.ensure_identity(&address).await {
        Ok(Some(identity)) => Json(identity).into_response(),
        Ok(None) => StatusCode::NOT_FOUND.into_response(),
        Err(e) => failed(e, &address),
    }
}
