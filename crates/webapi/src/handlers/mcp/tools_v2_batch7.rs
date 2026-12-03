//! Server information available to an authenticated mailbox.

use rmcp::ErrorData as McpError;
use rmcp::model::{CallToolResult, ContentBlock};
use rmcp::{tool, tool_router};

use super::MailrsMcpService;

#[tool_router(router = tool_router_v2_batch7, vis = "pub")]
impl MailrsMcpService {
    #[tool(
        description = "Return the mailrs server version (as compiled — matches `curl /api/health`'s server-header). Useful for an agent to check feature availability before falling back."
    )]
    async fn get_server_info(&self) -> Result<CallToolResult, McpError> {
        let _ = self.require_user()?;
        Ok(CallToolResult::success(vec![ContentBlock::text(
            serde_json::json!({
                "version": env!("CARGO_PKG_VERSION"),
                "product": "mailrs",
                "mcp_protocol": "2025-03-26",
            })
            .to_string(),
        )]))
    }
}
