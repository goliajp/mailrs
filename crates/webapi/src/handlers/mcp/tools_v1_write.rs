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
    #[tool(description = "List all managed domains (requires an admin permission).")]
    async fn list_domains(&self) -> Result<CallToolResult, McpError> {
        let user = self.require_user()?.to_string();
        self.require_route(&user, "/api/admin/domains").await?;
        let directory = self
            .state
            .core
            .list_domains()
            .await
            .map_err(|_| McpError::internal_error("domains read failed", None))?;
        Ok(CallToolResult::success(vec![ContentBlock::text(
            serde_json::json!({ "domains": directory.items }).to_string(),
        )]))
    }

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
        description = "Add an email alias on an existing hosted domain (requires an admin permission). Mail to `source_address` is delivered to `target_address`; an existing alias with the same source is replaced. Returns the alias id, which is its source address."
    )]
    async fn add_alias(
        &self,
        Parameters(params): Parameters<AddAliasParams>,
    ) -> Result<CallToolResult, McpError> {
        let user = self.require_user()?.to_string();
        self.require_confirmed()?;
        self.require_route(&user, "/api/admin/aliases").await?;
        crate::handlers::admin_directory::store_alias(
            &self.state,
            &params.source_address,
            &params.target_address,
        )
        .await
        .map_err(|code| match code {
            axum::http::StatusCode::UNPROCESSABLE_ENTITY => {
                McpError::invalid_params("the alias source must belong to a hosted domain", None)
            }
            axum::http::StatusCode::BAD_REQUEST => {
                McpError::invalid_params("invalid alias source address", None)
            }
            _ => McpError::internal_error(format!("add_alias: {code}"), None),
        })?;
        crate::handlers::audit::record(
            &user,
            "alias.create",
            &params.source_address,
            &format!("-> {} via mcp", params.target_address),
        );
        Ok(CallToolResult::success(vec![ContentBlock::text(
            serde_json::json!({ "id": params.source_address }).to_string(),
        )]))
    }

    #[tool(
        description = "Remove the alias whose source is `source_address` (requires an admin permission). Fails when no such alias exists."
    )]
    async fn remove_alias(
        &self,
        Parameters(params): Parameters<RemoveAliasParams>,
    ) -> Result<CallToolResult, McpError> {
        let user = self.require_user()?.to_string();
        self.require_confirmed()?;
        self.require_route(&user, "/api/admin/aliases/{id}").await?;
        crate::handlers::admin_directory::delete_alias(&self.state, &params.source_address)
            .await
            .map_err(|code| match code {
                axum::http::StatusCode::NOT_FOUND => McpError::invalid_params(
                    format!("remove_alias: no alias {}", params.source_address),
                    None,
                ),
                _ => McpError::internal_error(format!("remove_alias: {code}"), None),
            })?;
        crate::handlers::audit::record(&user, "alias.delete", &params.source_address, "via mcp");
        Ok(ok_result())
    }

    #[tool(description = "Add a managed domain (requires an admin permission).")]
    async fn add_domain(
        &self,
        Parameters(params): Parameters<DomainNameParams>,
    ) -> Result<CallToolResult, McpError> {
        let user = self.require_user()?.to_string();
        self.require_route(&user, "/api/admin/domains").await?;
        self.state
            .core
            .add_domain(&params.name)
            .await
            .map_err(|e| McpError::internal_error(format!("add_domain: {e}"), None))?;
        crate::handlers::audit::record(&user, "domain.create", &params.name, "via mcp");
        Ok(ok_result())
    }

    #[tool(
        description = "Remove a domain from the hosted directory while keeping accounts, aliases and mail (requires an admin permission)."
    )]
    async fn remove_domain(
        &self,
        Parameters(params): Parameters<DomainNameParams>,
    ) -> Result<CallToolResult, McpError> {
        let user = self.require_user()?.to_string();
        self.require_route(&user, "/api/admin/domains/{name}")
            .await?;
        self.state
            .core
            .remove_domain(&params.name)
            .await
            .map_err(|e| McpError::internal_error(format!("remove_domain: {e}"), None))?;
        crate::handlers::audit::record(&user, "domain.delete", &params.name, "via mcp");
        Ok(ok_result())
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

    #[tool(
        description = "List webhook subscriptions for an account (requires admin OR the caller owning the account)."
    )]
    async fn list_webhooks(
        &self,
        Parameters(params): Parameters<AddressParams>,
    ) -> Result<CallToolResult, McpError> {
        let user = self.require_user()?.to_string();
        // one's own account is read from the per-account store, where the
        // key is the owner; only an administrator reaches anyone else's
        let resp = if user == params.address {
            let items = crate::handlers::kevy_util::with_kevy(move |c| {
                mailrs_core_sidestate::families::webhooks::list(c, &user)
            })
            .map_err(|_| McpError::internal_error("list_webhooks", None))?;
            mailrs_core_api::method::admin::WebhookListResponse { items }
        } else {
            self.require_route(&user, "/api/admin/accounts/{address}/webhook-subscriptions")
                .await?;
            self.state
                .core
                .list_webhooks(&params.address)
                .await
                .map_err(|e| McpError::internal_error(format!("list_webhooks: {e}"), None))?
        };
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
        let resp = if user == params.account_address {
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
        } else {
            self.require_route(&user, "/api/admin/webhook-subscriptions")
                .await?;
            let req = mailrs_core_api::method::admin::CreateWebhookRequest {
                account_address: params.account_address.clone(),
                url: params.url.clone(),
                event_type: params.event_type.clone(),
                filter_sender: params.filter_sender,
                filter_thread_id: params.filter_thread_id,
            };
            self.state
                .core
                .create_webhook(&req)
                .await
                .map_err(|e| McpError::internal_error(format!("create_webhook: {e}"), None))?
        };
        crate::handlers::audit::record(
            &user,
            "webhook.create",
            &params.account_address,
            &format!("url={} event={}", params.url, params.event_type),
        );
        Ok(CallToolResult::success(vec![ContentBlock::text(
            serde_json::to_string(&resp).unwrap_or_default(),
        )]))
    }

    #[tool(description = "Delete a webhook subscription by id (requires an admin permission).")]
    async fn delete_webhook(
        &self,
        Parameters(params): Parameters<WebhookIdParams>,
    ) -> Result<CallToolResult, McpError> {
        let user = self.require_user()?.to_string();
        self.require_confirmed()?;
        self.require_route(&user, "/api/admin/webhook-subscriptions/{id}")
            .await?;
        self.state
            .core
            .delete_webhook(params.id)
            .await
            .map_err(|e| McpError::internal_error(format!("delete_webhook: {e}"), None))?;
        crate::handlers::audit::record(
            &user,
            "webhook.delete",
            &format!("id={}", params.id),
            "via mcp",
        );
        Ok(ok_result())
    }

    #[tool(description = "Read the admin audit log, newest first (super administrator only).")]
    async fn get_audit_log(
        &self,
        Parameters(params): Parameters<AuditQueryParams>,
    ) -> Result<CallToolResult, McpError> {
        let user = self.require_user()?.to_string();
        self.require_super(&user).await?;
        let limit = params.limit as i64;
        let rows = crate::handlers::kevy_util::with_kevy(move |c| {
            c.lrange(mailrs_core_sidestate::keys::admin::AUDIT_LOG, 0, limit - 1)
                .map_err(std::io::Error::from)
        })
        .map_err(|_| McpError::internal_error("audit read failed", None))?;
        let items: Vec<serde_json::Value> = rows
            .into_iter()
            .filter_map(|v| serde_json::from_slice(&v).ok())
            .map(|mut row| {
                crate::handlers::admin_audit::mask_json_row(&mut row);
                row
            })
            .collect();
        Ok(CallToolResult::success(vec![ContentBlock::text(
            serde_json::json!({ "entries": items }).to_string(),
        )]))
    }
}
