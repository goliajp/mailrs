//! Stateless MCP for a recently verified instance operator. Each JSON-RPC
//! request passes the same cookie, origin and CSRF checks as a management write.
mod accounts;
mod config;
mod directory;
mod distribution;
mod logs;
mod queue;

use super::mcp_ops_params::{
    OpsEndSilenceParams, OpsHistoryParams, OpsMaintenanceParams, OpsSilenceParams,
};
use super::{ManagementAdministrator, RecentManagement};
use crate::handlers::admin_ops_daemon::link::{self, MaintenanceAction, MaintenanceRequest};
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
struct ManagementTools {
    recent: RecentManagement,
    state: Arc<WebState>,
    operator: ManagementAdministrator,
    headers: HeaderMap,
}
fn refused(status: StatusCode) -> ErrorData {
    ErrorData::invalid_request(format!("request refused ({status})"), None)
}
fn result(data: serde_json::Value) -> CallToolResult {
    CallToolResult::success(vec![ContentBlock::text(data.to_string())])
}

fn ops_error(refusal: link::Refusal) -> ErrorData {
    if refusal.status.is_client_error() {
        ErrorData::invalid_params(refusal.message, None)
    } else {
        ErrorData::internal_error(refusal.message, None)
    }
}

#[tool_router(router = audit_ops_router)]
impl ManagementTools {
    #[tool(description = "Count mailbox directories and message files under the maildir root.")]
    async fn reconcile_maildir(&self) -> Result<CallToolResult, ErrorData> {
        let (root, users_scanned, messages_seen) =
            crate::handlers::admin_ops::audited_maildir_counts(&self.operator)
                .await
                .map_err(refused)?;
        Ok(result(
            serde_json::json!({"maildir_root":root,"users_scanned":users_scanned,"messages_seen":messages_seen}),
        ))
    }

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
    #[tool(
        description = "The ops daemon's state: `reach` says whether webapi reached it (`ok`, `not_configured`, `unreachable`, `refused`); with `ok`, `stale` says whether its last completed check is older than MAILRS_OPS_SILENT_SECS, and `state` has the alerts, silences, maintenance, rules and warnings. Requires a recently verified instance administrator."
    )]
    async fn get_ops_state(&self) -> Result<CallToolResult, ErrorData> {
        Ok(result(link::read_state(&self.operator.id).await))
    }

    #[tool(
        description = "The ops daemon's history since `since` (unix seconds, the last day by default): alert transitions, notifications, silence and maintenance events. Requires a recently verified instance administrator."
    )]
    async fn get_ops_history(
        &self,
        Parameters(p): Parameters<OpsHistoryParams>,
    ) -> Result<CallToolResult, ErrorData> {
        let v = link::read_history(&self.operator.id, p.since, p.limit)
            .await
            .map_err(ops_error)?;
        Ok(result(v))
    }

    #[tool(
        description = "Silence one ops rule, or one object of it, for `for_secs` seconds (required) with a reason; the caller is recorded. Requires a recently verified instance administrator."
    )]
    async fn set_ops_silence(
        &self,
        Parameters(p): Parameters<OpsSilenceParams>,
    ) -> Result<CallToolResult, ErrorData> {
        let req = link::SilenceRequest {
            rule: p.rule,
            object: p.object,
            for_secs: p.for_secs,
            reason: p.reason,
        };
        let v = link::silence(&self.operator.id, &req)
            .await
            .map_err(ops_error)?;
        Ok(result(v))
    }

    #[tool(
        description = "End an ops silence before its time, with a reason. Requires a recently verified instance administrator."
    )]
    async fn end_ops_silence(
        &self,
        Parameters(p): Parameters<OpsEndSilenceParams>,
    ) -> Result<CallToolResult, ErrorData> {
        let v = link::unsilence(&self.operator.id, &p.id, &p.reason)
            .await
            .map_err(ops_error)?;
        Ok(result(v))
    }

    #[tool(
        description = "Start, extend or end the ops daemon's maintenance state (`action`), with a reason; starting and extending need `for_secs`. While it is on, notifications are held and summed up when it ends. Requires a recently verified instance administrator."
    )]
    async fn set_ops_maintenance(
        &self,
        Parameters(p): Parameters<OpsMaintenanceParams>,
    ) -> Result<CallToolResult, ErrorData> {
        let action = match p.action.as_str() {
            "start" => MaintenanceAction::Start,
            "extend" => MaintenanceAction::Extend,
            "end" => MaintenanceAction::End,
            other => {
                return Err(ErrorData::invalid_params(
                    format!("action must be start, extend or end, not {other:?}"),
                    None,
                ));
            }
        };
        let req = MaintenanceRequest {
            action,
            for_secs: p.for_secs,
            reason: p.reason,
        };
        let v = link::change_maintenance(&self.operator.id, &req)
            .await
            .map_err(ops_error)?;
        Ok(result(v))
    }
}

impl ManagementTools {
    fn tools() -> rmcp::handler::server::router::tool::ToolRouter<Self> {
        Self::audit_ops_router()
            + Self::queue_router()
            + Self::logs_router()
            + Self::directory_router()
            + Self::distribution_router()
            + Self::config_router()
            + Self::accounts_router()
    }
}

#[tool_handler(router=Self::tools())]
impl ServerHandler for ManagementTools {
    fn get_info(&self) -> ServerConfig {
        ServerConfig::new(ServerCapabilities::builder().enable_tools().build()).with_server_info(
            Implementation::new("mailrs-management", env!("CARGO_PKG_VERSION")),
        )
    }
}

pub(crate) async fn handle(
    recent: RecentManagement,
    State(state): State<Arc<WebState>>,
    Extension(operator): Extension<ManagementAdministrator>,
    req: Request,
) -> Response {
    let tools = ManagementTools {
        recent,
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
