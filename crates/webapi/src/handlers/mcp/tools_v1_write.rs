//! The second half of the v1 MCP tools, in their own named router.
//!
//! Split out of `mcp/mod.rs` on 2026-08-02, which held all thirty-seven
//! v1 tools plus the service type, the router mount and the auth
//! middleware — 1,033 lines. Same shape as the `tools_v2_batch*` files:
//! one `#[tool_router]` block, combined in `mod.rs`.
//!
//! Tool **names** are the wire contract and must stay identical to the
//! monolith lane; `scripts/check-mcp-parity.sh` fails when they diverge.
//! Moving a tool between files
//! does not change its name, which is why this is safe to do at all.

use rmcp::ErrorData as McpError;
use rmcp::handler::server::wrapper::Parameters;
use rmcp::model::{CallToolResult, ContentBlock};
use rmcp::{tool, tool_router};

use super::MailrsMcpService;
use super::ok_result;
use super::params::*;

#[tool_router(router = tool_router_v1_write, vis = "pub")]
impl MailrsMcpService {
    #[tool(description = "Create a new account (requires an admin permission).")]
    async fn create_account(
        &self,
        Parameters(params): Parameters<CreateAccountParams>,
    ) -> Result<CallToolResult, McpError> {
        let user = self.require_user()?.to_string();
        self.require_confirmed()?;
        crate::handlers::kevy_util::require_permission(&self.state, &user, "admin.accounts")
            .await
            .map_err(|_| McpError::invalid_request("admin.accounts permission required", None))?;
        mailrs_auth_guard::password::check_new(&params.password)
            .map_err(|weak| McpError::invalid_params(weak.to_string(), None))?;
        crate::handlers::masked_email::refuse_if_masked(&params.address).map_err(|_| {
            McpError::invalid_params("that address is or was a masked address", None)
        })?;
        let req = mailrs_core_api::method::admin::AddAccountRequest {
            address: params.address,
            display_name: params.display_name,
            password: params.password,
            password_hash: None,
        };
        self.state
            .core
            .add_account_by(&req, &user)
            .await
            .map_err(|e| McpError::internal_error(format!("create_account: {e}"), None))?;
        Ok(ok_result())
    }

    #[tool(description = "Remove an account (requires an admin permission).")]
    async fn remove_account(
        &self,
        Parameters(params): Parameters<AddressParams>,
    ) -> Result<CallToolResult, McpError> {
        let user = self.require_user()?.to_string();
        self.require_confirmed()?;
        crate::handlers::kevy_util::require_permission(&self.state, &user, "admin.accounts")
            .await
            .map_err(|_| McpError::invalid_request("admin.accounts permission required", None))?;
        crate::handlers::grants::require_may_touch(&self.state, &user, &params.address)
            .await
            .map_err(|_| {
                McpError::invalid_request(
                    "only a super administrator changes a super administrator",
                    None,
                )
            })?;
        self.state
            .core
            .remove_account_by(&params.address, &user)
            .await
            .map_err(|e| McpError::internal_error(format!("remove_account: {e}"), None))?;
        crate::handlers::auth::revoke_all_access(&params.address).map_err(|code| {
            McpError::internal_error(format!("remove_account: revoking access: {code}"), None)
        })?;
        Ok(ok_result())
    }

    #[tool(
        description = "Restore a deleted account before its purge (super administrator, recent password confirmation): its mail, settings and group memberships come back as they were. Refused when the address is an account, is not waiting for a purge, or was deleted more than once and `parked` does not name which deletion to restore (the refusal lists them). Returns how many sends the delete had withheld went back to their scheduled time (`rescheduled`) and how many, whose time passed while the account was deleted, came back as drafts of the account and were not sent (`returned_as_drafts`)."
    )]
    async fn restore_account(
        &self,
        Parameters(params): Parameters<RestoreAccountParams>,
    ) -> Result<CallToolResult, McpError> {
        let user = self.require_user()?.to_string();
        self.require_confirmed()?;
        self.require_route(&user, "/api/admin/accounts/{address}/restore")
            .await?;
        let req = mailrs_core_api::method::admin::RestoreAccountRequest {
            by: user,
            parked: params.parked,
        };
        let back = self
            .state
            .core
            .restore_account(&params.address, &req)
            .await
            .map_err(|e| McpError::invalid_request(format!("restore_account: {e}"), None))?;
        Ok(CallToolResult::success(vec![ContentBlock::text(
            serde_json::json!({ "ok": true, "rescheduled": back.rescheduled,
                "returned_as_drafts": back.returned_as_drafts })
            .to_string(),
        )]))
    }

    #[tool(
        description = "Save or update the caller's own email signature. Returns the new id — pass it to `delete_signature` to remove."
    )]
    async fn save_signature(
        &self,
        Parameters(params): Parameters<SaveSignatureParams>,
    ) -> Result<CallToolResult, McpError> {
        let user = self.require_user()?.to_string();
        let req = mailrs_core_api::method::admin::SaveSignatureRequest {
            name: params.name.clone(),
            html: params.html,
            text_content: params.text_content,
            is_default: params.is_default,
        };
        let resp = self
            .state
            .core
            .save_signature(&user, &req)
            .await
            .map_err(|e| McpError::internal_error(format!("save_signature: {e}"), None))?;
        crate::handlers::audit::record(
            &user,
            "signature.save",
            &format!("id={}", resp.id),
            &params.name,
        );
        Ok(CallToolResult::success(vec![ContentBlock::text(
            serde_json::to_string(&resp).unwrap_or_default(),
        )]))
    }

    #[tool(description = "Delete one of the caller's own signatures by id.")]
    async fn delete_signature(
        &self,
        Parameters(params): Parameters<SignatureIdParams>,
    ) -> Result<CallToolResult, McpError> {
        let user = self.require_user()?.to_string();
        self.state
            .core
            .delete_signature(&user, params.id)
            .await
            .map_err(|e| McpError::internal_error(format!("delete_signature: {e}"), None))?;
        crate::handlers::audit::record(
            &user,
            "signature.delete",
            &format!("id={}", params.id),
            "via mcp",
        );
        Ok(ok_result())
    }

    #[tool(description = "List webhook subscriptions for the signed-in mailbox.")]
    async fn list_webhooks(
        &self,
        Parameters(params): Parameters<AddressParams>,
    ) -> Result<CallToolResult, McpError> {
        let user = self.require_user()?.to_string();
        if self.identity.session.is_none() || user != params.address {
            return Err(McpError::invalid_request(
                "mailbox owner session required",
                None,
            ));
        }
        let resp = crate::handlers::kevy_util::with_kevy(|db| {
            mailrs_core_sidestate::families::webhooks::inventory(db, &user)
        })
        .map_err(|_| McpError::internal_error("list_webhooks", None))?;
        Ok(CallToolResult::success(vec![ContentBlock::text(
            serde_json::to_string(&resp).unwrap_or_default(),
        )]))
    }

    #[tool(
        description = "Create a webhook subscription. Returns id + signing_secret — store the secret, it isn't returned again."
    )]
    async fn create_webhook(
        &self,
        Parameters(params): Parameters<CreateWebhookParams>,
    ) -> Result<CallToolResult, McpError> {
        let user = self.require_user()?.to_string();
        self.require_confirmed()?;
        if !mailrs_core_api::webhook_events::is_known(&params.event_type) {
            return Err(McpError::invalid_params(
                format!(
                    "unknown event_type {:?}; one of {}",
                    params.event_type,
                    mailrs_core_api::webhook_events::ALL.join(", ")
                ),
                None,
            ));
        }
        if user != params.account_address {
            return Err(McpError::invalid_request(
                "mailbox owner session required",
                None,
            ));
        }
        let resp = {
            let new = mailrs_core_sidestate::families::webhooks::NewWebhook {
                account_address: user.clone(),
                url: params.url.clone(),
                event_type: params.event_type.clone(),
                filter_sender: params.filter_sender,
                filter_thread_id: params.filter_thread_id,
            };
            let w = crate::handlers::kevy_util::with_kevy(move |c| {
                mailrs_core_sidestate::families::webhooks::create(c, new)
            })
            .map_err(|_| McpError::internal_error("create_webhook", None))?;
            mailrs_core_api::method::admin::CreateWebhookResponse {
                id: w.id,
                signing_secret: w.signing_secret,
            }
        };
        crate::handlers::audit::record(
            &user,
            "webhook.create",
            &params.account_address,
            &format!("id={} event={}", resp.id, params.event_type),
        );
        Ok(CallToolResult::success(vec![ContentBlock::text(
            serde_json::to_string(&resp).unwrap_or_default(),
        )]))
    }

    #[tool(description = "Delete a webhook subscription belonging to the signed-in mailbox.")]
    async fn delete_webhook(
        &self,
        Parameters(params): Parameters<WebhookIdParams>,
    ) -> Result<CallToolResult, McpError> {
        let user = self.require_user()?.to_string();
        self.require_confirmed()?;
        let removed = crate::handlers::kevy_util::with_kevy(|db| {
            mailrs_core_sidestate::families::webhooks::delete_owned(db, params.id, &user)
        })
        .map_err(|_| McpError::internal_error("delete_webhook", None))?;
        if !removed {
            return Err(McpError::invalid_params("subscription not found", None));
        }
        crate::handlers::audit::record(
            &user,
            "webhook.delete",
            &format!("id={}", params.id),
            "via mcp",
        );
        Ok(ok_result())
    }
}
