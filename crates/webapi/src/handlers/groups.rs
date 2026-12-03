//! Permission groups, their members, and email groups.

use axum::{
    Json,
    extract::{Extension, Path},
    http::StatusCode,
};

use crate::handlers::audit::record;
use crate::handlers::management_login::ManagementAdministrator;

use crate::handlers::complete::*;
use crate::handlers::kevy_util::with_kevy;
use mailrs_core_sidestate::families::group_purge;
use mailrs_core_sidestate::families::permission_groups::{
    self as groups, members_key, permissions_key,
};

pub async fn list_groups() -> Result<Json<serde_json::Value>, StatusCode> {
    let items = with_kevy(|c| Ok(groups::directory_rows(c)?))?;
    Ok(Json(serde_json::json!({ "items": items })))
}

#[derive(Debug, serde::Deserialize)]
pub struct CreateGroupRequest {
    #[serde(default)]
    pub name: String,
    #[serde(default)]
    pub description: String,
}

pub async fn create_group(
    Extension(operator): Extension<ManagementAdministrator>,
    Json(req): Json<CreateGroupRequest>,
) -> Result<Json<serde_json::Value>, StatusCode> {
    let name = req.name.trim().to_string();
    if name.is_empty() {
        return Err(StatusCode::BAD_REQUEST);
    }
    super::audit::record_required(&operator.id, "group.create.requested", &name, "")?;
    let row = with_kevy(|c| Ok(groups::create(c, &name, &req.description, now_secs())?))?;
    record(&operator.id, "group.create", &row["id"].to_string(), &name);
    Ok(Json(row))
}

/// DELETE /api/admin/groups/{id} — 409 for a builtin group.
pub async fn delete_group(
    Extension(operator): Extension<ManagementAdministrator>,
    Path(id): Path<i64>,
) -> Result<StatusCode, StatusCode> {
    super::audit::record_required(&operator.id, "group.delete.requested", &id.to_string(), "")?;
    match with_kevy(move |c| Ok(groups::delete(c, id)?))? {
        true => {
            record(&operator.id, "group.delete", &id.to_string(), "");
            Ok(StatusCode::NO_CONTENT)
        }
        false => Err(StatusCode::CONFLICT),
    }
}

pub async fn get_group_permissions(
    Path(id): Path<i64>,
) -> Result<Json<serde_json::Value>, StatusCode> {
    let key = permissions_key(id);
    let raw = with_kevy(move |c| c.smembers(key.as_bytes()).map_err(std::io::Error::from))?;
    let perms: Vec<String> = raw
        .into_iter()
        .filter_map(|b| String::from_utf8(b).ok())
        .collect();
    Ok(Json(serde_json::json!({ "permissions": perms })))
}

#[derive(Debug, serde::Deserialize)]
pub struct SetGroupPermissionsRequest {
    pub permissions: Vec<String>,
}

pub async fn set_group_permissions(
    Extension(operator): Extension<ManagementAdministrator>,
    Path(id): Path<i64>,
    Json(req): Json<SetGroupPermissionsRequest>,
) -> Result<StatusCode, StatusCode> {
    edit_group(
        &operator.id,
        id,
        "group.permissions_set",
        &req.permissions.join(","),
        groups::Edit::Permissions(&req.permissions),
    )
}

fn edit_group(
    actor: &str,
    id: i64,
    action: &str,
    detail: &str,
    edit: groups::Edit<'_>,
) -> Result<StatusCode, StatusCode> {
    let target = id.to_string();
    super::audit::record_required(actor, &format!("{action}.requested"), &target, detail)?;
    match with_kevy(|conn| Ok(groups::edit_mailbox_group(conn, id, edit)?))? {
        groups::EditResult::Missing => Err(StatusCode::NOT_FOUND),
        groups::EditResult::Protected => Err(StatusCode::FORBIDDEN),
        groups::EditResult::Applied => {
            record(actor, action, &target, detail);
            Ok(StatusCode::NO_CONTENT)
        }
    }
}

pub async fn list_group_members(
    Path(id): Path<i64>,
) -> Result<Json<serde_json::Value>, StatusCode> {
    let key = members_key(id);
    let raw = with_kevy(move |c| c.smembers(key.as_bytes()).map_err(std::io::Error::from))?;
    let members: Vec<String> = raw
        .into_iter()
        .filter_map(|b| String::from_utf8(b).ok())
        .collect();
    Ok(Json(serde_json::json!({ "members": members })))
}

#[derive(Debug, serde::Deserialize)]
pub struct AddGroupMemberRequest {
    pub address: String,
}

pub async fn add_group_member(
    axum::extract::State(state): axum::extract::State<std::sync::Arc<crate::WebState>>,
    Extension(operator): Extension<ManagementAdministrator>,
    Path(id): Path<i64>,
    Json(req): Json<AddGroupMemberRequest>,
) -> Result<StatusCode, StatusCode> {
    let address = req.address.trim().to_ascii_lowercase();
    if !state
        .core
        .login_principal(&address)
        .await
        .map_err(crate::handlers::admin::map_err)?
        .active
    {
        return Err(StatusCode::NOT_FOUND);
    }
    edit_group(
        &operator.id,
        id,
        "group.member_add",
        &address,
        groups::Edit::Add(&address),
    )
}

pub async fn remove_group_member(
    Extension(operator): Extension<ManagementAdministrator>,
    Path((id, address)): Path<(i64, String)>,
) -> Result<StatusCode, StatusCode> {
    edit_group(
        &operator.id,
        id,
        "group.member_remove",
        &address,
        groups::Edit::Remove(&address),
    )
}

pub async fn list_permissions() -> Json<serde_json::Value> {
    Json(serde_json::json!({ "permissions": groups::MAILBOX_GRANTS }))
}

pub async fn list_email_groups() -> Result<Json<serde_json::Value>, StatusCode> {
    let items = with_kevy(mailrs_core_sidestate::families::email_groups::list)?;
    Ok(Json(serde_json::json!({ "items": items })))
}

#[derive(Debug, serde::Deserialize)]
pub struct CreateEmailGroupRequest {
    #[serde(default)]
    pub address: String,
    /// The domain the group belongs to. Sent by the UI and stored by the
    /// monolith (`crates/server/src/web/admin/email_groups.rs`); this
    /// handler did not name it, so — every field here being defaulted, no
    /// 422 was raised — the value was dropped and the group was created
    /// without it.
    #[serde(default)]
    pub domain: String,
    #[serde(default)]
    pub name: String,
    /// Same as `domain`: sent, previously dropped.
    #[serde(default)]
    pub description: String,
    /// Initial membership, written to the member set. The UI creates
    /// groups empty and adds members through
    /// `POST /admin/email-groups/{id}/members`.
    #[serde(default)]
    pub members: Vec<String>,
}

pub async fn create_email_group(
    Extension(operator): Extension<ManagementAdministrator>,
    Json(req): Json<CreateEmailGroupRequest>,
) -> Result<Json<serde_json::Value>, StatusCode> {
    create_distribution_group(&operator.id, req)
}

pub(crate) fn create_distribution_group(
    actor: &str,
    req: CreateEmailGroupRequest,
) -> Result<Json<serde_json::Value>, StatusCode> {
    crate::handlers::masked_email::refuse_if_masked(&req.address)?;
    super::audit::record_required(actor, "email_group.create.requested", &req.address, "")?;
    let g = with_kevy(|c| {
        mailrs_core_sidestate::families::email_groups::create(
            c,
            &req.address,
            &req.domain,
            &req.name,
            &req.description,
            &req.members,
            now_secs(),
        )
        .map_err(std::io::Error::from)
    })?
    .ok_or(StatusCode::CONFLICT)?;
    record(
        actor,
        "email_group.create",
        &g["id"].to_string(),
        &req.address,
    );
    Ok(Json(g))
}

/// DELETE /api/admin/email-groups/{id} — the group is out of use at once
/// (no longer listed, routed or anyone's team); its team working state is
/// kept until the purge, which the core runs once the retention period of
/// deleted accounts has passed. Asked here, the core purges at once under 0
/// days and finds nothing due otherwise. The one writer of the delete's
/// audit line (`email_group.soft_deleted`): the MCP tool comes through here.
pub async fn delete_email_group(
    axum::extract::State(state): axum::extract::State<std::sync::Arc<crate::WebState>>,
    Extension(operator): Extension<ManagementAdministrator>,
    Path(id): Path<i64>,
) -> Result<StatusCode, StatusCode> {
    delete_distribution_group(&state, &operator.id, id).await
}

pub(crate) async fn delete_distribution_group(
    state: &crate::WebState,
    actor: &str,
    id: i64,
) -> Result<StatusCode, StatusCode> {
    super::audit::record_required(actor, "email_group.delete.requested", &id.to_string(), "")?;
    let deleted = with_kevy(move |c| group_purge::soft_delete(c, id, actor, now_secs()))?;
    if deleted && let Err(e) = state.core.group_purge(false, Some(id)).await {
        tracing::error!(error = %e, gid = id, "purging the deleted group failed; the core's retention task retries");
    }
    Ok(StatusCode::NO_CONTENT)
}
