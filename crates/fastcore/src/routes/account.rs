//! Account and alias administration.

use std::sync::Arc;

use axum::Json;
use axum::extract::{Path, State};

use crate::*;

#[derive(serde::Deserialize)]
pub(crate) struct AliasBody {
    pub(crate) source: String,
    pub(crate) target: String,
}

/// GET `/v1/admin/aliases:local` — list every fastcore-embedded alias.
pub(crate) async fn list_local_aliases(
    State(state): State<Arc<FastcoreState>>,
    axum::extract::Query(query): axum::extract::Query<
        mailrs_core_api::method::admin::InventoryQuery,
    >,
) -> Result<Json<serde_json::Value>, axum::http::StatusCode> {
    let items = state.alias_store.list().map_err(|err| {
        tracing::error!(%err, "list_local_aliases failed");
        axum::http::StatusCode::INTERNAL_SERVER_ERROR
    })?;
    if query.migration_inventory {
        let aliases: Vec<_> = items
            .into_iter()
            .map(
                |(source, target)| mailrs_core_api::method::admin::MigrationAlias {
                    source,
                    target,
                    active: true,
                    alias_type: "alias".into(),
                },
            )
            .collect();
        return Ok(Json(serde_json::json!({ "aliases": aliases })));
    }
    let payload: Vec<serde_json::Value> = items
        .into_iter()
        .map(|(source, target)| serde_json::json!({"source": source, "target": target}))
        .collect();
    Ok(Json(serde_json::json!({ "items": payload })))
}

/// POST `/v1/admin/aliases:local` — insert/replace one alias entry.
pub(crate) async fn upsert_local_alias(
    State(state): State<Arc<FastcoreState>>,
    Json(body): Json<AliasBody>,
) -> axum::response::Response {
    if body.source.is_empty() || body.target.is_empty() {
        return axum::http::StatusCode::BAD_REQUEST.into_response();
    }
    if !body.source.eq_ignore_ascii_case(&body.target) {
        use mailrs_core_routes::store::AccountStore;
        for source in [&body.source, &body.source.to_ascii_lowercase()] {
            match state.exists(source).await {
                Ok(true) => return axum::http::StatusCode::CONFLICT.into_response(),
                Err(_) => return axum::http::StatusCode::INTERNAL_SERVER_ERROR.into_response(),
                Ok(false) => {}
            }
        }
    }
    match state.alias_store.upsert(&body.source, &body.target) {
        Ok(()) => axum::http::StatusCode::NO_CONTENT.into_response(),
        Err(e) => {
            tracing::error!(err = %e, source = %body.source, "upsert_alias failed");
            axum::http::StatusCode::INTERNAL_SERVER_ERROR.into_response()
        }
    }
}

/// DELETE `/v1/admin/aliases:local/{source}` — drop one alias entry.
pub(crate) async fn delete_local_alias_route(
    State(state): State<Arc<FastcoreState>>,
    Path(source): Path<String>,
) -> axum::response::Response {
    match state.alias_store.delete(&source) {
        Ok(_) => axum::http::StatusCode::NO_CONTENT.into_response(),
        Err(e) => {
            tracing::error!(err = %e, %source, "delete_alias failed");
            axum::http::StatusCode::INTERNAL_SERVER_ERROR.into_response()
        }
    }
}
