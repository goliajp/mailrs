//! v2.0.0 MCP tool batch 2 — misc admin read tools (queue introspection,
//! group membership, maildir reconcile). Continues the split laid out
//! in `tools_v2_batch1.rs`.

use rmcp::ErrorData as McpError;
use rmcp::model::{CallToolResult, ContentBlock};
use rmcp::{tool, tool_router};

use super::MailrsMcpService;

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
}
