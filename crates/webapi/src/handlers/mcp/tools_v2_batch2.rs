//! v2.0.0 MCP tool batch 2 — misc admin read tools (queue introspection,
//! group membership, maildir reconcile). Continues the split laid out
//! in `tools_v2_batch1.rs`.

use rmcp::ErrorData as McpError;
use rmcp::handler::server::wrapper::Parameters;
use rmcp::model::{CallToolResult, ContentBlock};
use rmcp::{tool, tool_router};

use super::MailrsMcpService;
use super::params_email_groups::EmailGroupIdParams;
use crate::handlers::kevy_util::with_kevy;

#[tool_router(router = tool_router_v2_batch2, vis = "pub")]
impl MailrsMcpService {
    #[tool(
        description = "Count the mailboxes and message files in the maildir tree. Read-only; it does not compare them with the index or repair anything. Admin-gated."
    )]
    async fn reconcile_maildir(&self) -> Result<CallToolResult, McpError> {
        let user = self.require_user()?.to_string();
        self.require_route(&user, "/api/admin/reconcile-maildir")
            .await?;
        let root = std::env::var("MAILRS_MAILDIR").unwrap_or_else(|_| "/data/maildir".into());
        let (users_scanned, messages_seen) = crate::handlers::admin_ops::scan_maildir(root.clone())
            .await
            .map_err(|_| McpError::internal_error("maildir scan unavailable", None))?;
        Ok(CallToolResult::success(vec![ContentBlock::text(
            serde_json::json!({
                "users_scanned": users_scanned,
                "messages_seen": messages_seen,
                "maildir_root": root,
            })
            .to_string(),
        )]))
    }

    #[tool(
        description = "List the members of a distribution email group by id. Admin-gated. Companion to list_email_groups."
    )]
    async fn get_email_group_members(
        &self,
        Parameters(params): Parameters<EmailGroupIdParams>,
    ) -> Result<CallToolResult, McpError> {
        let user = self.require_user()?.to_string();
        self.require_route(&user, "/api/admin/email-groups/{id}/members")
            .await?;
        let key = mailrs_core_sidestate::families::email_groups::members_key(params.id);
        let members = with_kevy(move |c| c.smembers(key.as_bytes()).map_err(std::io::Error::from))
            .map_err(|_| McpError::internal_error("kevy read", None))?;
        let items: Vec<String> = members
            .into_iter()
            .filter_map(|v| String::from_utf8(v).ok())
            .collect();
        Ok(CallToolResult::success(vec![ContentBlock::text(
            serde_json::json!({ "group_id": params.id, "items": items }).to_string(),
        )]))
    }
}
