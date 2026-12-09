//! Administrators delegated to some hosted domains, and the list of all.

use axum::{
    Json,
    http::StatusCode,
    response::{IntoResponse, Response},
};
use mailrs_core_sidestate::installation::administrators;
use serde::Deserialize;
use serde_json::{Value, json};

use super::{ManagementAdministrator, store, token};

#[derive(Deserialize)]
pub(crate) struct Delegate {
    username: String,
    domains: std::collections::BTreeSet<String>,
}

pub(crate) async fn add_delegated_administrator(
    axum::extract::State(state): axum::extract::State<std::sync::Arc<crate::WebState>>,
    axum::Extension(actor): axum::Extension<ManagementAdministrator>,
    Json(req): Json<Delegate>,
) -> Result<Response, StatusCode> {
    let (username, domains) = hosted_delegation(&state, req).await?;
    if domains.is_empty() {
        return Err(StatusCode::UNPROCESSABLE_ENTITY);
    }
    let output = store(move |db| {
        let grant = token()?;
        let admin = administrators::create_delegated(db, &username, domains, &actor.id, &grant)?;
        Ok(json!({"administrator": admin, "enrollment_grant": grant, "expires_in": 600}))
    })
    .await?;
    Ok((StatusCode::CREATED, Json(output)).into_response())
}

async fn hosted_delegation(
    state: &crate::WebState,
    req: Delegate,
) -> Result<(String, std::collections::BTreeSet<String>), StatusCode> {
    let username = mailrs_core_sidestate::installation::normalize_username(&req.username)
        .map_err(|_| StatusCode::BAD_REQUEST)?;
    let domains: std::collections::BTreeSet<_> = req
        .domains
        .into_iter()
        .map(|d| d.to_ascii_lowercase())
        .collect();
    if domains.is_empty() {
        return Ok((username, domains));
    }
    let directory = state
        .core
        .list_domains()
        .await
        .map_err(|_| StatusCode::SERVICE_UNAVAILABLE)?;
    if !domains.iter().all(|name| {
        directory
            .items
            .iter()
            .any(|d| d.name.eq_ignore_ascii_case(name))
    }) {
        return Err(StatusCode::UNPROCESSABLE_ENTITY);
    }
    Ok((username, domains))
}

#[derive(Deserialize)]
pub(crate) struct SetDomains {
    #[serde(flatten)]
    delegation: Delegate,
    revision: u64,
}

pub(crate) async fn set_delegated_domains(
    axum::extract::State(state): axum::extract::State<std::sync::Arc<crate::WebState>>,
    axum::Extension(actor): axum::Extension<ManagementAdministrator>,
    axum::extract::Path(id): axum::extract::Path<String>,
    Json(req): Json<SetDomains>,
) -> Result<Json<ManagementAdministrator>, StatusCode> {
    let (username, domains) = hosted_delegation(&state, req.delegation).await?;
    let admin = store(move |db| {
        administrators::set_domains(db, &username, &id, req.revision, domains, &actor.id)
    })
    .await?;
    Ok(Json(admin))
}

pub(crate) async fn list_administrators() -> Result<Json<Value>, StatusCode> {
    store(|db| {
        let items = administrators::list(db)?;
        let status = mailrs_core_sidestate::installation::recovery::status(db)?;
        Ok(Json(json!({ "items": items, "recovery_kit": {
            "generation": status["generation"], "remaining": status["remaining"]
        }})))
    })
    .await
}
