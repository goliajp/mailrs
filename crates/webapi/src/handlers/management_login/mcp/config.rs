//! Instance settings and greylist rules use the same validation, actor and audit as REST.
use super::{ManagementTools, refused, result};
use crate::handlers::{
    complete as api,
    mcp::{
        GreylistLocalAddParams, GreylistLocalRemoveParams, SetSystemConfigParams,
        SystemConfigKeyParams, ok_result,
    },
};
use axum::{Extension, Json, extract::Path, http::StatusCode};
use rmcp::{
    ErrorData, handler::server::wrapper::Parameters, model::CallToolResult, tool, tool_router,
};

#[tool_router(router = config_router, vis = "pub(super)")]
impl ManagementTools {
    #[tool(
        description = "List installation settings with their effective value, source and editability."
    )]
    async fn get_system_config(&self) -> Result<CallToolResult, ErrorData> {
        Ok(result(api::get_system_config().await.map_err(refused)?.0))
    }

    #[tool(
        description = "Set an editable installation setting. Call get_system_config for supported keys."
    )]
    async fn set_system_config(
        &self,
        Parameters(p): Parameters<SetSystemConfigParams>,
    ) -> Result<CallToolResult, ErrorData> {
        api::put_system_config_key(
            Extension(self.operator.clone()),
            Path(p.key),
            Json(api::SetSystemConfigRequest { value: p.value }),
        )
        .await
        .map_err(|(status, Json(body))| {
            if status == StatusCode::BAD_REQUEST {
                ErrorData::invalid_params(
                    body["error"]
                        .as_str()
                        .unwrap_or("invalid setting")
                        .to_owned(),
                    None,
                )
            } else {
                refused(status)
            }
        })?;
        Ok(ok_result())
    }

    #[tool(description = "Remove a system configuration override and its edit metadata.")]
    async fn reset_system_config(
        &self,
        Parameters(p): Parameters<SystemConfigKeyParams>,
    ) -> Result<CallToolResult, ErrorData> {
        api::delete_system_config_key(Extension(self.operator.clone()), Path(p.key))
            .await
            .map_err(refused)?;
        Ok(ok_result())
    }

    #[tool(description = "List local greylist allow and block rules.")]
    async fn list_greylist_local(&self) -> Result<CallToolResult, ErrorData> {
        Ok(result(api::list_greylist_local().await.map_err(refused)?.0))
    }

    #[tool(
        description = "Add a local greylist rule for an email address, domain or CIDR. white and whitelist bypass greylisting, black and blacklist reject mail."
    )]
    async fn greylist_local_add(
        &self,
        Parameters(p): Parameters<GreylistLocalAddParams>,
    ) -> Result<CallToolResult, ErrorData> {
        let req = api::CreateGreylistRequest {
            kind: api::kind_of_value(p.address_or_domain.trim()).to_owned(),
            list: p.list_type,
            value: p.address_or_domain,
            note: None,
        };
        Ok(result(
            api::create_greylist_entry(Extension(self.operator.clone()), Json(req))
                .await
                .map_err(refused)?
                .0,
        ))
    }

    #[tool(description = "Remove a local greylist rule using its numeric or string ID.")]
    async fn greylist_local_remove(
        &self,
        Parameters(p): Parameters<GreylistLocalRemoveParams>,
    ) -> Result<CallToolResult, ErrorData> {
        api::delete_greylist_entry(Extension(self.operator.clone()), Path(p.id.to_string()))
            .await
            .map_err(refused)?;
        Ok(ok_result())
    }
}
