//! Distribution groups in the installation directory.
use super::{ManagementTools, refused, result};
use crate::handlers::{
    admin_directory, groups,
    mcp::{
        CreateEmailGroupParams, EmailGroupIdNumParams, EmailGroupIdParams, EmailGroupMemberParams,
        ok_result,
    },
};
use axum::{Json, extract::Path};
use rmcp::{
    ErrorData as McpError, handler::server::wrapper::Parameters, model::CallToolResult, tool,
    tool_router,
};

#[tool_router(router = distribution_router, vis = "pub(super)")]
impl ManagementTools {
    #[tool(description = "List distribution groups.")]
    async fn list_email_groups(&self) -> Result<CallToolResult, McpError> {
        Ok(result(
            groups::list_email_groups().await.map_err(refused)?.0,
        ))
    }
    #[tool(description = "List member addresses for a distribution group.")]
    async fn get_email_group_members(
        &self,
        Parameters(p): Parameters<EmailGroupIdParams>,
    ) -> Result<CallToolResult, McpError> {
        let Json(mut rows) = admin_directory::list_email_group_members(Path(p.id))
            .await
            .map_err(refused)?;
        rows["group_id"] = p.id.into();
        Ok(result(rows))
    }

    #[tool(
        description = "Create an email distribution group. Members receive copies of mail sent to the group address. Admin-gated."
    )]
    async fn create_email_group(
        &self,
        Parameters(params): Parameters<CreateEmailGroupParams>,
    ) -> Result<CallToolResult, McpError> {
        // The tool's parameters do not change — they are a contract with
        // the agents calling it. `domain` is not one of them because the
        // address already carries it, so it is taken from there;
        // `description` has no parameter and stays empty rather than being
        // invented.
        let domain = params
            .address
            .rsplit_once('@')
            .map(|(_, d)| d.to_string())
            .unwrap_or_default();
        let req = groups::CreateEmailGroupRequest {
            address: params.address,
            domain,
            name: params.name,
            description: String::new(),
            members: params.members,
        };
        let Json(group) =
            groups::create_distribution_group(&self.operator.id, req).map_err(refused)?;
        Ok(result(group))
    }

    #[tool(description = "Delete an email distribution group by id. Admin-gated.")]
    async fn delete_email_group(
        &self,
        Parameters(params): Parameters<EmailGroupIdNumParams>,
    ) -> Result<CallToolResult, McpError> {
        groups::delete_distribution_group(&self.state, &self.operator.id, params.id)
            .await
            .map_err(refused)?;
        Ok(ok_result())
    }

    #[tool(
        description = "Add a member address to an email distribution group. Admin-gated. Use `get_email_group_members` to read the current roster."
    )]
    async fn add_email_group_member(
        &self,
        Parameters(params): Parameters<EmailGroupMemberParams>,
    ) -> Result<CallToolResult, McpError> {
        admin_directory::add_distribution_member(
            &self.operator.id,
            params.group_id,
            &params.address,
        )
        .map_err(refused)?;
        Ok(ok_result())
    }

    #[tool(description = "Remove a member address from an email distribution group. Admin-gated.")]
    async fn remove_email_group_member(
        &self,
        Parameters(params): Parameters<EmailGroupMemberParams>,
    ) -> Result<CallToolResult, McpError> {
        admin_directory::remove_distribution_member(
            &self.operator.id,
            params.group_id,
            &params.address,
        )
        .map_err(refused)?;
        Ok(ok_result())
    }
}
