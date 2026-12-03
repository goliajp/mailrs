//! Installation administrator operations on mailbox accounts.
use super::{ManagementTools, refused, result};
use crate::handlers::{
    admin_directory,
    mcp::{
        AccountForwardsParams, AccountSendAsParams, AddressParams, CreateAccountParams,
        RestoreAccountParams, SetAccountForwardsParams, SetAccountPasswordParams,
        SetAccountSendAsParams, ok_result,
    },
};
use axum::{
    Extension, Json,
    extract::{Path, State},
};
use rmcp::{
    ErrorData as McpError, handler::server::wrapper::Parameters, model::CallToolResult, tool,
    tool_router,
};

#[tool_router(router = accounts_router, vis = "pub(super)")]
impl ManagementTools {
    #[tool(
        description = "Reset an account's password and sign its sessions out. The plaintext is Argon2-hashed here and only the hash reaches the mail store. Agent keys stay, unless `compromised_revoke_key_ids` is given: then every agent key is revoked, and it must list the ids of all of them as `list_account_agent_keys` shows them (otherwise `key_list_changed` with the current keys). Requires recent instance administrator authentication."
    )]
    async fn set_account_password(
        &self,
        Parameters(params): Parameters<SetAccountPasswordParams>,
    ) -> Result<CallToolResult, McpError> {
        use crate::handlers::admin_directory::ResetRefused;
        let named = params.compromised_revoke_key_ids.as_deref();
        let done = crate::handlers::admin_directory::reset_password(
            &self.state,
            &self.operator,
            "via management mcp",
            &params.address.to_ascii_lowercase(),
            &params.password,
            named,
        )
        .await;
        match done {
            Ok(done) => Ok(result(serde_json::json!({
                "ok": true, "sessions_revoked": done.sessions_revoked,
                "agent_keys_revoked": done.agent_keys_revoked, "app_passwords_revoked": done.app_passwords_revoked
            }))),
            Err(ResetRefused::Weak(_)) => Err(McpError::invalid_params(
                "the new password does not meet the password rules",
                None,
            )),
            Err(ResetRefused::KeyListChanged(keys)) => Err(McpError::invalid_request(
                "key_list_changed",
                Some(serde_json::json!({ "keys": keys })),
            )),
            Err(ResetRefused::Status(s)) => Err(McpError::internal_error(
                format!("set_account_password: {s}"),
                None,
            )),
        }
    }

    #[tool(
        description = "List the account's agent key IDs and recorded use times before a compromise reset."
    )]
    async fn list_account_agent_keys(
        &self,
        Parameters(p): Parameters<AddressParams>,
    ) -> Result<CallToolResult, McpError> {
        let rows = admin_directory::list_account_agent_keys(
            self.recent,
            State(self.state.clone()),
            Path(p.address),
        )
        .await
        .map_err(refused)?;
        Ok(result(rows.0))
    }
    #[tool(description = "Read the account's local delivery targets.")]
    async fn get_account_forwards(
        &self,
        Parameters(p): Parameters<AccountForwardsParams>,
    ) -> Result<CallToolResult, McpError> {
        let Json(list) = admin_directory::get_account_forwards(
            State(self.state.clone()),
            Path(p.address.clone()),
        )
        .await
        .map_err(refused)?;
        Ok(result(
            serde_json::json!({"address":p.address,"forward_to":list.forward_to}),
        ))
    }
    #[tool(
        description = "Replace the account's local delivery targets. An empty list clears them."
    )]
    async fn set_account_forwards(
        &self,
        Parameters(p): Parameters<SetAccountForwardsParams>,
    ) -> Result<CallToolResult, McpError> {
        admin_directory::set_account_forwards(
            State(self.state.clone()),
            Extension(self.operator.clone()),
            Path(p.address),
            Json(admin_directory::LocalForwards {
                forward_to: p.forward_to,
            }),
        )
        .await
        .map_err(refused)?;
        Ok(ok_result())
    }
    #[tool(description = "Read the account's explicit sender address grants.")]
    async fn get_account_send_as(
        &self,
        Parameters(p): Parameters<AccountSendAsParams>,
    ) -> Result<CallToolResult, McpError> {
        let Json(list) = admin_directory::get_account_send_as(
            State(self.state.clone()),
            Path(p.address.clone()),
        )
        .await
        .map_err(refused)?;
        Ok(result(
            serde_json::json!({"address":p.address,"send_as":list.send_as}),
        ))
    }
    #[tool(
        description = "Replace the account's explicit sender address grants. An empty list clears them."
    )]
    async fn set_account_send_as(
        &self,
        Parameters(p): Parameters<SetAccountSendAsParams>,
    ) -> Result<CallToolResult, McpError> {
        admin_directory::set_account_send_as(
            State(self.state.clone()),
            Extension(self.operator.clone()),
            Path(p.address),
            Json(mailrs_core_api::method::admin::SendAsList { send_as: p.send_as }),
        )
        .await
        .map_err(refused)?;
        Ok(ok_result())
    }
    #[tool(description = "List mailbox accounts in the installation directory.")]
    async fn list_accounts(&self) -> Result<CallToolResult, McpError> {
        let Json(accounts) = admin_directory::list_accounts(
            State(self.state.clone()),
            Extension(self.operator.clone()),
        )
        .await
        .map_err(refused)?;
        Ok(result(serde_json::json!(accounts)))
    }
    #[tool(description = "Create a mailbox account on a hosted domain with an initial password.")]
    async fn create_account(
        &self,
        Parameters(p): Parameters<CreateAccountParams>,
    ) -> Result<CallToolResult, McpError> {
        let response = admin_directory::add_account(
            State(self.state.clone()),
            Extension(self.operator.clone()),
            Json(admin_directory::AddAccountRequest {
                address: p.address,
                display_name: p.display_name,
                password: p.password,
            }),
        )
        .await
        .map_err(refused)?;
        if !response.status().is_success() {
            return Err(McpError::invalid_params(
                "The initial password does not meet the password rules.",
                None,
            ));
        }
        Ok(ok_result())
    }
    #[tool(description = "Remove a mailbox and revoke its sessions and keys.")]
    async fn remove_account(
        &self,
        Parameters(p): Parameters<AddressParams>,
    ) -> Result<CallToolResult, McpError> {
        admin_directory::remove_account(
            State(self.state.clone()),
            Extension(self.operator.clone()),
            Path(p.address),
        )
        .await
        .map_err(refused)?;
        Ok(ok_result())
    }
    #[tool(
        description = "Restore a deleted mailbox before purge. When multiple deletions are available, choose a parked directory from the refusal. Returns rescheduled and returned_as_drafts counts."
    )]
    async fn restore_account(
        &self,
        Parameters(p): Parameters<RestoreAccountParams>,
    ) -> Result<CallToolResult, McpError> {
        let back =
            admin_directory::restore_mailbox(&self.state, &self.operator, &p.address, p.parked)
                .await
                .map_err(|e| McpError::invalid_request(format!("restore_account: {e}"), None))?;
        Ok(result(
            serde_json::json!({"ok":true,"rescheduled":back.rescheduled,"returned_as_drafts":back.returned_as_drafts}),
        ))
    }
}
