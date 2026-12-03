//! Personal encryption key operations.

use axum::Json;
use axum::extract::Path;
use rmcp::ErrorData as McpError;
use rmcp::handler::server::wrapper::Parameters;
use rmcp::model::CallToolResult;
use rmcp::{tool, tool_router};

use super::params::{DeleteEncryptionKeyParams, SetEncryptionKeyParams};
use super::{MailrsMcpService, ok_result};
use crate::handlers::conversations::AuthedUser;

/// Unwrap the `{success, message}` envelope the keys handlers return
/// so an MCP caller sees a failure as an error, not as a success body.
fn unwrap_key_result(v: serde_json::Value) -> Result<CallToolResult, McpError> {
    if v.get("success").and_then(|s| s.as_bool()) == Some(true) {
        return Ok(ok_result());
    }
    let msg = v
        .get("message")
        .and_then(|m| m.as_str())
        .unwrap_or("key operation failed")
        .to_string();
    Err(McpError::invalid_params(msg, None))
}

#[tool_router(router = tool_router_v2_batch13, vis = "pub")]
impl MailrsMcpService {
    #[tool(
        description = "Upload or replace the caller's own PGP public key or S/MIME certificate. key_type must be 'pgp' or 'smime'."
    )]
    async fn set_encryption_key(
        &self,
        Parameters(params): Parameters<SetEncryptionKeyParams>,
    ) -> Result<CallToolResult, McpError> {
        let user = self.require_user()?.to_string();
        let req = crate::handlers::keys::SetKeyRequest {
            public_key: params.public_key,
            fingerprint: params.fingerprint,
        };
        let Json(res) = crate::handlers::keys::set_key(
            axum::Extension(AuthedUser(user)),
            Path(params.key_type),
            Json(req),
        )
        .await;
        unwrap_key_result(res)
    }

    #[tool(
        description = "Delete the caller's own PGP public key or S/MIME certificate. key_type must be 'pgp' or 'smime'."
    )]
    async fn delete_encryption_key(
        &self,
        Parameters(params): Parameters<DeleteEncryptionKeyParams>,
    ) -> Result<CallToolResult, McpError> {
        let user = self.require_user()?.to_string();
        let Json(res) = crate::handlers::keys::delete_key(
            axum::Extension(AuthedUser(user)),
            Path(params.key_type),
        )
        .await;
        unwrap_key_result(res)
    }
}
