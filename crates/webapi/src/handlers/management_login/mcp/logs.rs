//! Review the installation audit trail and authentication events.
use super::{ManagementTools, refused, result};
use crate::handlers::{admin_audit, admin_auth_events};
use rmcp::{
    ErrorData, handler::server::wrapper::Parameters, model::CallToolResult, tool, tool_router,
};
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};

#[derive(Debug, Default, Deserialize, Serialize, JsonSchema)]
struct AuthEventsParams {
    /// Only attempts naming this account.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub account: Option<String>,
    /// Only attempts from this client address.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub source: Option<String>,
    /// Only this outcome: ok, bad-password, no-account, locked,
    /// mfa-required, mfa-failed, denied-by-allowlist, disabled.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub result: Option<String>,
    /// Only this way in: web, verify, imap, pop3, smtp, managesieve, dav, jmap,
    /// api-key, oidc.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub channel: Option<String>,
    /// Unix seconds, inclusive.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub since: Option<u64>,
    /// Unix seconds, inclusive.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub until: Option<u64>,
    /// At most this many (100 by default, 1000 at most).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub limit: Option<usize>,
}

#[derive(Debug, Deserialize, JsonSchema)]
struct AuditQueryParams {
    /// Number of recent audit rows (default 50, maximum 200).
    #[serde(default = "default_audit_mcp_limit")]
    pub limit: u32,
}

fn default_audit_mcp_limit() -> u32 {
    50
}

#[tool_router(router = logs_router, vis = "pub(super)")]
impl ManagementTools {
    #[tool(
        description = "Read recent audit facts, with masked addresses and a maximum of 200 entries."
    )]
    async fn get_audit_log(
        &self,
        Parameters(args): Parameters<AuditQueryParams>,
    ) -> Result<CallToolResult, ErrorData> {
        let entries: Vec<_> = admin_audit::newest_rows(args.limit)
            .map_err(refused)?
            .into_iter()
            .filter_map(|raw| serde_json::from_slice(&raw).ok())
            .map(|mut row| {
                admin_audit::mask_json_row(&mut row);
                row
            })
            .collect();
        Ok(result(serde_json::json!({"entries":entries})))
    }

    #[tool(
        description = "List recent sign-in events, filtered by account, source, outcome, channel or time."
    )]
    async fn list_auth_events(
        &self,
        Parameters(args): Parameters<AuthEventsParams>,
    ) -> Result<CallToolResult, ErrorData> {
        let query = serde_json::to_value(args)
            .and_then(serde_json::from_value)
            .map_err(|err| ErrorData::invalid_params(err.to_string(), None))?;
        let items = admin_auth_events::auth_events(query)
            .await
            .map_err(refused)?;
        Ok(result(serde_json::json!({"items":items})))
    }
}
