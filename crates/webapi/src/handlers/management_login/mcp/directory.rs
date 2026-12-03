//! The management MCP directory uses the same operations and audit requirements as REST.
use super::{ManagementTools, refused, result};
use crate::handlers::{
    admin_directory as api,
    mcp::{AddAliasParams, DomainNameParams, RemoveAliasParams, ok_result},
};
use axum::{
    Extension, Json,
    extract::{Path, State},
};
use rmcp::{
    ErrorData, handler::server::wrapper::Parameters, model::CallToolResult, tool, tool_router,
};

#[tool_router(router = directory_router, vis = "pub(super)")]
impl ManagementTools {
    #[tool(description = "List hosted domains.")]
    async fn list_domains(&self) -> Result<CallToolResult, ErrorData> {
        let Json(rows) =
            api::list_domains(State(self.state.clone()), Extension(self.operator.clone()))
                .await
                .map_err(refused)?;
        Ok(result(serde_json::json!({"domains": rows["items"]})))
    }

    #[tool(description = "Add a hosted domain.")]
    async fn add_domain(
        &self,
        Parameters(p): Parameters<DomainNameParams>,
    ) -> Result<CallToolResult, ErrorData> {
        api::add_domain(
            State(self.state.clone()),
            Extension(self.operator.clone()),
            Json(api::AddDomainBody { name: p.name }),
        )
        .await
        .map_err(refused)?;
        Ok(ok_result())
    }

    #[tool(description = "Remove a hosted domain while keeping its accounts, aliases and mail.")]
    async fn remove_domain(
        &self,
        Parameters(p): Parameters<DomainNameParams>,
    ) -> Result<CallToolResult, ErrorData> {
        api::remove_domain(
            State(self.state.clone()),
            Extension(self.operator.clone()),
            Path(p.name),
        )
        .await
        .map_err(refused)?;
        Ok(ok_result())
    }

    #[tool(
        description = "List aliases by source address, target address and domain. The source address is the alias ID."
    )]
    async fn list_aliases_admin(&self) -> Result<CallToolResult, ErrorData> {
        let Json(rows) =
            api::list_aliases(State(self.state.clone()), Extension(self.operator.clone()))
                .await
                .map_err(refused)?;
        Ok(result(rows))
    }

    #[tool(description = "Create or replace an incoming mail alias on a hosted domain.")]
    async fn add_alias(
        &self,
        Parameters(p): Parameters<AddAliasParams>,
    ) -> Result<CallToolResult, ErrorData> {
        let Json(row) = api::add_alias(
            State(self.state.clone()),
            Extension(self.operator.clone()),
            Json(api::AddAliasRequest {
                source_address: p.source_address,
                target_address: p.target_address,
            }),
        )
        .await
        .map_err(|response| refused(response.status()))?;
        Ok(result(row))
    }

    #[tool(description = "Remove an alias by its source address.")]
    async fn remove_alias(
        &self,
        Parameters(p): Parameters<RemoveAliasParams>,
    ) -> Result<CallToolResult, ErrorData> {
        api::remove_alias(
            State(self.state.clone()),
            Extension(self.operator.clone()),
            Path(p.source_address),
        )
        .await
        .map_err(refused)?;
        Ok(ok_result())
    }
}
