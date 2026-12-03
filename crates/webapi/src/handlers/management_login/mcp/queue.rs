//! Installation-wide queue tools. Individual mailbox scheduling stays on /mcp.
use super::{ManagementTools, refused, result};
use crate::handlers::{admin_outbound_pause as paused, complete, kevy_util::with_kevy};
use axum::{Extension, Json, extract::Path};
use mailrs_core_sidestate::families::outbound::{FAILED_SET, PENDING_IDX, SCHEDULED_IDX};
use rmcp::{
    ErrorData, handler::server::wrapper::Parameters, model::CallToolResult, tool, tool_router,
};
use serde_json::json;

#[derive(serde::Deserialize, schemars::JsonSchema)]
#[serde(deny_unknown_fields)]
struct ResumeOutbound {
    address: String,
    held: paused::HeldChoice,
}

#[derive(serde::Deserialize, schemars::JsonSchema)]
#[serde(deny_unknown_fields)]
struct RetryQueue {
    /// ID from a delivery waiting for its next attempt.
    id: String,
}

#[tool_router(router = queue_router, vis = "pub(super)")]
impl ManagementTools {
    #[tool(description = "Return the number of pending outbound deliveries.")]
    async fn get_queue(&self) -> Result<CallToolResult, ErrorData> {
        let pending = with_kevy(|db| Ok(db.llen(PENDING_IDX)?)).map_err(refused)?;
        Ok(result(json!({"pending": pending})))
    }

    #[tool(
        description = "Release a delivery waiting for its next retry. A terminal failure has no retained message to send."
    )]
    async fn retry_queue_message(
        &self,
        Parameters(args): Parameters<RetryQueue>,
    ) -> Result<CallToolResult, ErrorData> {
        let id = args
            .id
            .parse::<i64>()
            .map_err(|_| ErrorData::invalid_params("expected a delivery ID", None))?;
        match complete::queue_retry(Extension(self.operator.clone()), Path(id)).await {
            Ok(_) => Ok(result(json!({"ok":true,"id":args.id,"requeued":"pending"}))),
            Err(axum::http::StatusCode::CONFLICT | axum::http::StatusCode::NOT_FOUND) => Ok(
                result(json!({"ok":false,"reason":"delivery is not awaiting retry"})),
            ),
            Err(status) => Err(refused(status)),
        }
    }
    #[tool(
        description = "List active outbound deliveries, with envelope addresses and delivery metadata."
    )]
    async fn list_admin_queue(&self) -> Result<CallToolResult, ErrorData> {
        let mut items = with_kevy(complete::active_queue_rows).map_err(refused)?;
        for row in &mut items {
            row["id"] = row["id"].to_string().into();
        }
        Ok(result(json!({ "items": items })))
    }

    #[tool(description = "List terminally failed outbound delivery IDs.")]
    async fn list_failed_outbound(&self) -> Result<CallToolResult, ErrorData> {
        let raw = with_kevy(|c| Ok(c.smembers(FAILED_SET)?)).map_err(refused)?;
        let ids: Vec<_> = raw
            .into_iter()
            .filter_map(|id| String::from_utf8(id).ok())
            .collect();
        Ok(result(json!({ "items": ids })))
    }

    #[tool(
        description = "List scheduled outbound deliveries with their scheduled_at Unix timestamp."
    )]
    async fn list_scheduled_outbound(&self) -> Result<CallToolResult, ErrorData> {
        let items = with_kevy(|c| {
            let mut items = Vec::new();
            for member in c.zrange(SCHEDULED_IDX, 0, -1)? {
                if let Some(score) = c.zscore(SCHEDULED_IDX, &member)?
                    && let Ok(id) = String::from_utf8(member)
                {
                    items.push(json!({"id":id, "scheduled_at":score as i64}));
                }
            }
            Ok(items)
        })
        .map_err(refused)?;
        Ok(result(json!({ "items": items })))
    }

    #[tool(
        description = "List accounts with paused outbound mail, reasons and held message counts."
    )]
    async fn list_outbound_paused(&self) -> Result<CallToolResult, ErrorData> {
        Ok(result(paused::list_paused().await.map_err(refused)?.0))
    }

    #[tool(description = "End an account's outbound pause and send or discard its held messages.")]
    async fn resume_outbound_paused(
        &self,
        Parameters(args): Parameters<ResumeOutbound>,
    ) -> Result<CallToolResult, ErrorData> {
        let done = paused::resume(
            Extension(self.operator.clone()),
            Path(args.address),
            Json(paused::ResumeRequest { held: args.held }),
        )
        .await
        .map_err(refused)?;
        Ok(result(json!(done.0)))
    }
}
