//! v2 MCP tool batch 11 — account credentials + permission-group
//! membership. Two-lane parity with the monolith's `set_account_password`
//! / `get_account_permissions` / `add_account_to_group` /
//! `remove_account_from_group`.
//!
//! Data access mirrors the fastcore REST handlers: the password goes
//! through the `set_account_password` core RPC (webapi hashes locally,
//! same as `handlers::auth::change_password`), group membership lives
//! in the network-kevy `admin:groups:<id>:members` sets written by
//! `handlers::complete::{add,remove}_group_member`.

use rmcp::ErrorData as McpError;
use rmcp::handler::server::wrapper::Parameters;
use rmcp::model::{CallToolResult, ContentBlock};
use rmcp::{tool, tool_router};

use super::params::{AccountGroupParams, AddressParams};
use super::{MailrsMcpService, ok_result};
use crate::handlers::kevy_util::with_kevy;

use mailrs_core_sidestate::families::permission_groups;

#[tool_router(router = tool_router_v2_batch11, vis = "pub")]
impl MailrsMcpService {
    #[tool(
        description = "List the permission groups an account belongs to. Scans `list_groups` and reports which ones carry the address. Admin-gated."
    )]
    async fn get_account_permissions(
        &self,
        Parameters(params): Parameters<AddressParams>,
    ) -> Result<CallToolResult, McpError> {
        let user = self.require_user()?.to_string();
        self.require_route(&user, "/api/admin/accounts/{address}/groups")
            .await?;
        // Same RPC `require_admin` itself resolves through, so the
        // answer here is exactly what the gate would decide.
        let perms = self
            .state
            .core
            .effective_permissions(&params.address)
            .await
            .map_err(|e| McpError::internal_error(format!("effective_permissions: {e}"), None))?;
        Ok(CallToolResult::success(vec![ContentBlock::text(
            serde_json::json!({
                "address": perms.address,
                "permissions": perms.permissions,
                "groups": perms.groups,
                "is_super": perms.is_super,
                "send_as": perms.send_as,
            })
            .to_string(),
        )]))
    }

    #[tool(
        description = "Add an account to a permission group. Use `list_groups` to find group ids. Admin-gated."
    )]
    async fn add_account_to_group(
        &self,
        Parameters(params): Parameters<AccountGroupParams>,
    ) -> Result<CallToolResult, McpError> {
        let user = self.require_user()?.to_string();
        self.require_confirmed()?;
        self.require_route(&user, "/api/admin/groups/{id}/members")
            .await?;
        let carries = crate::handlers::grants::group_permissions(params.group_id)
            .map_err(|_| McpError::internal_error("group permissions unreadable", None))?;
        crate::handlers::grants::require_may_grant(&self.state, &user, &carries)
            .await
            .map_err(|_| {
                McpError::invalid_request("that group grants what you may not grant", None)
            })?;
        with_kevy(|c| {
            Ok(permission_groups::add_member(
                c,
                params.group_id,
                &params.address,
            )?)
        })
        .map_err(|_| McpError::internal_error("group member add failed", None))?;
        crate::handlers::audit::record(
            &user,
            "group.member_add",
            &params.group_id.to_string(),
            &params.address,
        );
        Ok(ok_result())
    }

    #[tool(description = "Remove an account from a permission group. Admin-gated.")]
    async fn remove_account_from_group(
        &self,
        Parameters(params): Parameters<AccountGroupParams>,
    ) -> Result<CallToolResult, McpError> {
        let user = self.require_user()?.to_string();
        self.require_confirmed()?;
        self.require_route(&user, "/api/admin/groups/{id}/members")
            .await?;
        with_kevy(|c| {
            Ok(permission_groups::remove_member(
                c,
                params.group_id,
                &params.address,
            )?)
        })
        .map_err(|_| McpError::internal_error("group member remove failed", None))?;
        crate::handlers::audit::record(
            &user,
            "group.member_remove",
            &params.group_id.to_string(),
            &params.address,
        );
        Ok(ok_result())
    }
}
