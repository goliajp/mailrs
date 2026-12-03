//! Aliases and domains.

use std::sync::Arc;

use axum::{
    Json,
    extract::{Path, State},
    http::StatusCode,
};

use mailrs_core_api::method::admin as wire;

use crate::core_rpc::CoreRpcState;

// ── source-keyed alias API (v2 switchable-core boundary) ─────────────
// Both cores serve these identical routes: kevy is natively source-keyed,
// PG delegates to DomainStore::{upsert,remove}_alias_by_source. This is
// the backend-neutral alias surface webapi + mailrs-core-sync drive.

#[derive(serde::Deserialize)]
pub struct LocalAliasBody {
    pub source: String,
    pub target: String,
}

/// GET /v1/admin/aliases:local — `{ items: [{source, target}] }`.
pub async fn list_local_aliases(
    State(state): State<Arc<CoreRpcState>>,
    axum::extract::Query(query): axum::extract::Query<
        mailrs_core_api::method::admin::InventoryQuery,
    >,
) -> Result<Json<serde_json::Value>, StatusCode> {
    let rows = state.domain.list_aliases().await.map_err(|e| {
        tracing::warn!(error = %e, "list_local_aliases failed");
        StatusCode::INTERNAL_SERVER_ERROR
    })?;
    if query.migration_inventory {
        let aliases: Vec<_> = rows
            .into_iter()
            .map(|a| wire::MigrationAlias {
                source: a.source_address,
                target: a.target_address,
                active: a.active,
                alias_type: a.alias_type,
            })
            .collect();
        return Ok(Json(serde_json::json!({ "aliases": aliases })));
    }
    let items: Vec<serde_json::Value> = rows
        .into_iter()
        .map(|a| serde_json::json!({"source": a.source_address, "target": a.target_address}))
        .collect();
    Ok(Json(serde_json::json!({ "items": items })))
}

/// POST /v1/admin/aliases:local — insert/replace one alias by source.
pub async fn upsert_local_alias(
    State(state): State<Arc<CoreRpcState>>,
    Json(body): Json<LocalAliasBody>,
) -> Result<StatusCode, StatusCode> {
    if body.source.is_empty() || body.target.is_empty() {
        return Err(StatusCode::BAD_REQUEST);
    }
    if !body.source.eq_ignore_ascii_case(&body.target) {
        use mailrs_core_routes::store::AccountStore;
        for source in [&body.source, &body.source.to_ascii_lowercase()] {
            match state.exists(source).await {
                Ok(true) => return Err(StatusCode::CONFLICT),
                Err(_) => return Err(StatusCode::INTERNAL_SERVER_ERROR),
                Ok(false) => {}
            }
        }
    }
    state
        .domain
        .upsert_alias_by_source(&body.source, &body.target)
        .await
        .map_err(|e| {
            tracing::warn!(error = %e, source = %body.source, "upsert_local_alias failed");
            StatusCode::INTERNAL_SERVER_ERROR
        })?;
    Ok(StatusCode::NO_CONTENT)
}

/// DELETE /v1/admin/aliases:local/{source}
pub async fn delete_local_alias(
    State(state): State<Arc<CoreRpcState>>,
    Path(source): Path<String>,
) -> Result<StatusCode, StatusCode> {
    state
        .domain
        .remove_alias_by_source(&source)
        .await
        .map_err(|e| {
            tracing::warn!(error = %e, %source, "delete_local_alias failed");
            StatusCode::INTERNAL_SERVER_ERROR
        })?;
    Ok(StatusCode::NO_CONTENT)
}

// ── domains ─────────────────────────────────────────────────────────

/// GET /v1/admin/domains
pub async fn list_domains(
    State(state): State<Arc<CoreRpcState>>,
) -> Result<Json<wire::DomainListResponse>, StatusCode> {
    let rows = state.domain.list_domains().await.map_err(|e| {
        tracing::warn!(error = %e, "list_domains failed");
        StatusCode::INTERNAL_SERVER_ERROR
    })?;
    let items = rows
        .into_iter()
        .map(|d| wire::DomainWire {
            name: d.name,
            created_at: d.created_at,
        })
        .collect();
    Ok(Json(wire::DomainListResponse { items }))
}

/// POST /v1/admin/domains
pub async fn add_domain(
    State(state): State<Arc<CoreRpcState>>,
    Json(req): Json<wire::AddDomainRequest>,
) -> Result<StatusCode, StatusCode> {
    let now = chrono::Utc::now().timestamp();
    state.domain.add_domain(&req.name, now).await.map_err(|e| {
        tracing::warn!(error = %e, name = %req.name, "add_domain failed");
        StatusCode::INTERNAL_SERVER_ERROR
    })?;
    Ok(StatusCode::NO_CONTENT)
}

/// DELETE /v1/admin/domains/{name}
pub async fn remove_domain(
    State(state): State<Arc<CoreRpcState>>,
    Path(name): Path<String>,
) -> Result<StatusCode, StatusCode> {
    let removed = state.domain.remove_domain(&name).await.map_err(|e| {
        tracing::warn!(error = %e, name = %name, "remove_domain failed");
        StatusCode::INTERNAL_SERVER_ERROR
    })?;
    if removed {
        Ok(StatusCode::NO_CONTENT)
    } else {
        Err(StatusCode::NOT_FOUND)
    }
}
