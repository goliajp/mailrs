//! Accounts: create, edit, password, quota, overrides.

use std::sync::Arc;

use axum::{
    Json,
    extract::{Extension, Path, State},
    http::StatusCode,
};
use mailrs_core_api::method::admin as wire;
use mailrs_core_sidestate::families::permission_groups;

use crate::WebState;
use crate::handlers::admin::map_err;
use crate::handlers::kevy_util::with_kevy;
use mailrs_core_sidestate::families::mailbox_overrides;

/// GET /api/admin/accounts
pub async fn list_accounts(
    State(state): State<Arc<WebState>>,
    Extension(operator): Extension<super::ManagementAdministrator>,
) -> Result<Json<wire::AccountListResponse>, StatusCode> {
    let mut directory = state.core.list_accounts().await.map_err(map_err)?;
    if let mailrs_core_api::management::ManagementScope::Domains { .. } = &operator.scope {
        directory.items.retain_mut(|row| {
            let Some((_, domain)) = row.address.rsplit_once('@') else {
                return false;
            };
            if !domain.eq_ignore_ascii_case(&row.domain) || !operator.scope.permits_domain(domain) {
                return false;
            }
            row.recovery_email = None;
            row.password_cleared_by = None;
            true
        });
    }
    Ok(Json(directory))
}

/// Body of `POST /api/admin/accounts`. A password and nothing else: the
/// core also takes a ready hash, and passing one on from here would let an
/// administrator set someone's password to a value they know.
#[derive(Debug, serde::Deserialize)]
pub struct AddAccountRequest {
    pub address: String,
    pub display_name: String,
    pub password: String,
}

/// POST /api/admin/accounts — provision a new account in fastcore, which
/// owns the embedded kevy accounts live in. 409 when the address exists:
/// creating never rewrites an account.
pub async fn add_account(
    State(state): State<Arc<WebState>>,
    Extension(operator): Extension<super::ManagementAdministrator>,
    Json(req): Json<AddAccountRequest>,
) -> Result<axum::response::Response, StatusCode> {
    let address = req.address.to_ascii_lowercase();
    super::directory_address_scope(&operator, &address)?;
    let (_, domain) =
        mailrs_core_sidestate::families::account_purge::maildir::address_parts(&address)
            .map_err(|_| StatusCode::BAD_REQUEST)?;
    super::require_hosted_domain(&state, domain).await?;
    use axum::response::IntoResponse;
    if let Err(weak) = mailrs_auth_guard::password::check_new(&req.password) {
        return Ok(crate::handlers::auth::password::refused(weak));
    }
    crate::handlers::masked_email::refuse_if_masked(&address)?;
    let req = wire::AddAccountRequest {
        address,
        display_name: req.display_name,
        password: req.password,
        password_hash: None,
    };
    super::super::audit::record_required(
        &operator.id,
        "account.create.requested",
        &req.address,
        "",
    )?;
    // The core records the outcome using the same administrator ID.
    state
        .core
        .add_account_by(&req, &operator.id)
        .await
        .map_err(map_err)?;
    Ok(StatusCode::NO_CONTENT.into_response())
}

/// DELETE /api/admin/accounts/{address} — remove the account in fastcore,
/// then end every session and agent key the address holds.
pub async fn remove_account(
    State(state): State<Arc<WebState>>,
    Extension(operator): Extension<super::ManagementAdministrator>,
    Path(address): Path<String>,
) -> Result<StatusCode, StatusCode> {
    let address = address.to_ascii_lowercase();
    crate::handlers::audit::record_required(
        &operator.id,
        "account.delete.requested",
        &address,
        "",
    )?;
    // the core writes the audit row
    state
        .core
        .remove_account_by(&address, &operator.id)
        .await
        .map_err(map_err)?;
    // after the account is gone, so no sign-in can slip in behind it
    crate::handlers::auth::revoke_all_access(&address)?;
    Ok(StatusCode::NO_CONTENT)
}

#[derive(Debug, serde::Deserialize)]
pub struct SetAccountPasswordRequest {
    pub password: String,
    /// Present for a reset after a compromise: every agent key is revoked,
    /// and these must be the ids of all of them, as listed to the admin.
    #[serde(default)]
    pub compromised: Option<Compromised>,
}

#[derive(Debug, serde::Deserialize)]
pub struct Compromised {
    pub revoke_key_ids: Vec<i64>,
}

/// POST /api/admin/accounts/{address}/password — a new password, and the
/// account's sessions signed out. 204 for a routine reset; 200 with what
/// was revoked for one after a compromise; 409 `key_list_changed` with the
/// current keys when the ids named are not all of them.
pub(crate) async fn set_account_password(
    _: crate::handlers::management_login::RecentManagement,
    State(state): State<Arc<WebState>>,
    Extension(operator): Extension<super::ManagementAdministrator>,
    Path(address): Path<String>,
    Json(req): Json<SetAccountPasswordRequest>,
) -> Result<axum::response::Response, StatusCode> {
    use axum::response::IntoResponse;
    let address = address.to_ascii_lowercase();
    let named = req
        .compromised
        .as_ref()
        .map(|c| c.revoke_key_ids.as_slice());
    match super::reset_password(
        &state,
        super::ResetActor::Management(&operator),
        &address,
        &req.password,
        named,
    )
    .await
    {
        Ok(done) if named.is_some() => Ok(Json(done).into_response()),
        Ok(_) => Ok(StatusCode::NO_CONTENT.into_response()),
        Err(super::ResetRefused::Weak(resp)) => Ok(resp),
        Err(super::ResetRefused::KeyListChanged(keys)) => Ok((
            StatusCode::CONFLICT,
            Json(serde_json::json!({ "error": "key_list_changed", "keys": keys })),
        )
            .into_response()),
        Err(super::ResetRefused::Status(s)) => Err(s),
    }
}

/// GET /api/admin/accounts/{address}/agent-keys — the keys a compromise
/// reset would revoke, with when each was last used.
pub(crate) async fn list_account_agent_keys(
    _: crate::handlers::management_login::RecentManagement,
    State(state): State<Arc<WebState>>,
    Path(address): Path<String>,
) -> Result<Json<serde_json::Value>, StatusCode> {
    let address = address.to_ascii_lowercase();
    state
        .core
        .login_principal(&address)
        .await
        .map_err(map_err)?;
    let items = with_kevy(move |c| super::key_rows(c, &address))?;
    Ok(Json(serde_json::json!({
        "items": items,
        "last_use_recorded_since": super::LAST_USE_RECORDED_SINCE,
    })))
}

pub use wire::AccountProfilePatch as UpdateAccountRequest;

pub async fn update_account(
    State(state): State<Arc<WebState>>,
    Extension(operator): Extension<super::ManagementAdministrator>,
    Path(address): Path<String>,
    Json(req): Json<UpdateAccountRequest>,
) -> Result<StatusCode, StatusCode> {
    let address = address.to_ascii_lowercase();
    super::directory_address_scope(&operator, &address)?;
    if req.recovery_email.is_some()
        && operator.scope != mailrs_core_api::management::ManagementScope::Instance
    {
        return Err(StatusCode::FORBIDDEN);
    }
    let fields = match (&req.display_name, &req.recovery_email) {
        (Some(_), Some(_)) => "display_name,recovery_email",
        (Some(_), None) => "display_name",
        (None, Some(_)) => "recovery_email",
        (None, None) => return Ok(StatusCode::NO_CONTENT),
    };
    crate::handlers::audit::record_required(
        &operator.id,
        "account.update.requested",
        &address,
        fields,
    )?;
    state
        .core
        .set_account_profile(&address, &req)
        .await
        .map_err(map_err)?;
    crate::handlers::audit::record(&operator.id, "account.update", &address, fields);
    Ok(StatusCode::NO_CONTENT)
}

/// GET /api/admin/accounts/{address}/quota — the stored quota in bytes,
/// read from fastcore, which holds the account. 404 for no such account.
pub async fn get_account_quota(
    State(state): State<Arc<WebState>>,
    Extension(operator): Extension<super::ManagementAdministrator>,
    Path(address): Path<String>,
) -> Result<Json<wire::GetQuotaResponse>, StatusCode> {
    super::directory_address_scope(&operator, &address)?;
    state
        .core
        .get_quota(&address)
        .await
        .map(Json)
        .map_err(map_err)
}

#[derive(Debug, serde::Deserialize)]
pub struct SetQuotaRequest {
    pub quota_bytes: i64,
}

/// POST /api/admin/accounts/{address}/quota — patch `quota_bytes` via
/// fastcore RPC. `-1` sentinel means unlimited.
pub async fn set_account_quota(
    State(state): State<Arc<WebState>>,
    Extension(operator): Extension<super::ManagementAdministrator>,
    Path(address): Path<String>,
    Json(req): Json<SetQuotaRequest>,
) -> Result<StatusCode, StatusCode> {
    super::directory_address_scope(&operator, &address)?;
    let address = address.to_ascii_lowercase();
    if req.quota_bytes < -1 {
        return Err(StatusCode::UNPROCESSABLE_ENTITY);
    }
    crate::handlers::audit::record_required(
        &operator.id,
        "account.quota.requested",
        &address,
        &req.quota_bytes.to_string(),
    )?;
    let wire_req = wire::SetQuotaRequest {
        quota_bytes: req.quota_bytes,
    };
    state
        .core
        .set_quota(&address, &wire_req)
        .await
        .map_err(map_err)?;
    crate::handlers::audit::record(
        &operator.id,
        "account.quota",
        &address,
        &format!("{} bytes", req.quota_bytes),
    );
    Ok(StatusCode::NO_CONTENT)
}

/// GET /api/admin/accounts/{address}/groups — names of the permission
/// groups whose member set holds the account.
pub async fn list_account_groups(
    State(state): State<Arc<WebState>>,
    Path(address): Path<String>,
) -> Result<Json<serde_json::Value>, StatusCode> {
    let address = address.to_ascii_lowercase();
    state
        .core
        .login_principal(&address)
        .await
        .map_err(map_err)?;
    let held = with_kevy(move |c| {
        permission_groups::groups_of(c, &address).map_err(std::io::Error::from)
    })?;
    let groups: Vec<String> = held.into_iter().map(|g| g.name).collect();
    Ok(Json(serde_json::json!({ "groups": groups })))
}

async fn override_owner(
    state: &WebState,
    address: &str,
) -> Result<wire::AccountIdentity, StatusCode> {
    let principal = state.core.login_principal(address).await.map_err(map_err)?;
    if !principal.active {
        return Err(StatusCode::NOT_FOUND);
    }
    principal.identity.ok_or(StatusCode::CONFLICT)
}

pub async fn get_account_overrides(
    State(state): State<Arc<WebState>>,
    Path(address): Path<String>,
) -> Result<Json<mailbox_overrides::Snapshot>, StatusCode> {
    let identity = override_owner(&state, &address.to_ascii_lowercase()).await?;
    Ok(Json(with_kevy(|conn| {
        mailbox_overrides::snapshot(conn, identity)
    })?))
}

pub async fn set_account_overrides(
    State(state): State<Arc<WebState>>,
    Extension(operator): Extension<super::ManagementAdministrator>,
    Path(address): Path<String>,
    Json(snapshot): Json<mailbox_overrides::Snapshot>,
) -> Result<StatusCode, StatusCode> {
    let expected = snapshot.revision.clone();
    let req = snapshot.into_settings();
    if !req.valid() {
        return Err(StatusCode::BAD_REQUEST);
    }
    let identity = override_owner(&state, &address.to_ascii_lowercase()).await?;
    let target = identity.principal_id.0.to_string();
    let detail = serde_json::to_string(&req).map_err(|_| StatusCode::INTERNAL_SERVER_ERROR)?;
    super::super::audit::record_required(
        &operator.id,
        "overrides.update.requested",
        &target,
        &detail,
    )?;
    let applied = with_kevy(|conn| {
        if !mailbox_overrides::replace_if_current(conn, identity, &expected, &req)? {
            return Ok(false);
        }
        if req.denies("mail.read") {
            mailrs_core_sidestate::keys::signout::publish(conn, &address.to_ascii_lowercase())?;
        }
        Ok(true)
    })?;
    if !applied {
        return Err(StatusCode::CONFLICT);
    }
    super::super::audit::record(&operator.id, "overrides.update", &target, &detail);
    Ok(StatusCode::NO_CONTENT)
}
