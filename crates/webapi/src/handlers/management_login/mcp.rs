//! Stateless MCP for a recently verified instance operator. Each JSON-RPC
//! request passes the same cookie, origin and CSRF checks as a management write.
use super::{ManagementAdministrator, RecentManagement};
use crate::handlers::mcp::{AuditListConversationsParams as List, AuditReadThreadParams as Read};
use crate::{WebState, handlers::audit_read};
use axum::{
    Extension,
    extract::{Request, State},
    http::{HeaderMap, StatusCode},
    response::{IntoResponse, Response},
};
use rmcp::{
    ErrorData, ServerHandler,
    handler::server::wrapper::Parameters,
    model::{CallToolResult, ContentBlock, Implementation, ServerCapabilities, ServerConfig},
    tool, tool_handler, tool_router,
    transport::streamable_http_server::{
        StreamableHttpServerConfig, StreamableHttpService, session::local::LocalSessionManager,
    },
};
use std::sync::Arc;

#[derive(Clone)]
struct AuditTools {
    state: Arc<WebState>,
    operator: ManagementAdministrator,
    headers: HeaderMap,
}
fn refused(status: StatusCode) -> ErrorData {
    ErrorData::invalid_request(format!("audit request refused ({status})"), None)
}
fn result(data: serde_json::Value) -> CallToolResult {
    CallToolResult::success(vec![ContentBlock::text(data.to_string())])
}

#[tool_router]
impl AuditTools {
    #[tool(
        description = "List the target mailbox's conversation metadata. Body previews are omitted."
    )]
    async fn audit_list_conversations(
        &self,
        Parameters(args): Parameters<List>,
    ) -> Result<CallToolResult, ErrorData> {
        let rows = audit_read::list_metadata(
            &self.state,
            &self.operator,
            audit_read::AuditConversationsQuery {
                user: Some(args.target_user.clone()),
                limit: args.limit.unwrap_or(20).min(50),
            },
            "via mcp",
        )
        .await
        .map_err(refused)?
        .0;
        Ok(result(
            serde_json::json!({"target_user":args.target_user,"items":rows["items"]}),
        ))
    }

    #[tool(
        description = "Read the thread authorized by the current session's X-Mailrs-Audit-Grant header."
    )]
    async fn audit_read_thread(
        &self,
        Parameters(args): Parameters<Read>,
    ) -> Result<CallToolResult, ErrorData> {
        let thread = audit_read::read_thread(
            &self.state,
            &self.operator,
            &self.headers,
            args.thread_id,
            audit_read::AuditConvMessagesQuery {
                user: args.target_user,
            },
            "mcp",
        )
        .await
        .map_err(refused)?
        .0;
        let messages:Vec<_>=thread["items"].as_array().into_iter().flatten().map(|msg|serde_json::json!({
            "uid":msg["uid"],"sender":msg["sender"],"recipients":msg["recipients"],"subject":msg["subject"],"internal_date":msg["internal_date"],"text_body":msg["text_body"],"attachments":msg["attachments"],"message_id":msg["message_id"]
        })).collect();
        Ok(result(
            serde_json::json!({"target_user":thread["user"],"thread_id":thread["thread_id"],"messages":messages}),
        ))
    }
}

#[tool_handler(router=Self::tool_router())]
impl ServerHandler for AuditTools {
    fn get_info(&self) -> ServerConfig {
        ServerConfig::new(ServerCapabilities::builder().enable_tools().build()).with_server_info(
            Implementation::new("mailrs-management", env!("CARGO_PKG_VERSION")),
        )
    }
}

pub(crate) async fn handle(
    _: RecentManagement,
    State(state): State<Arc<WebState>>,
    Extension(operator): Extension<ManagementAdministrator>,
    req: Request,
) -> Response {
    let tools = AuditTools {
        state,
        operator,
        headers: req.headers().clone(),
    };
    let config = StreamableHttpServerConfig::default()
        .with_legacy_session_mode(false)
        .with_json_response(true)
        .disable_allowed_hosts()
        .disable_allowed_origins();
    let service = StreamableHttpService::new(
        move || Ok(tools.clone()),
        Arc::new(LocalSessionManager::default()),
        config,
    );
    service.handle(req).await.into_response()
}
