//! Instance ownership lifecycle. Writes pass the common recent-passkey and CSRF gate.
use super::{ManagementAdministrator, RecentManagement};
use axum::{Extension, Json, extract::Path, http::StatusCode};
use mailrs_core_sidestate::installation::recovery::handoff;
use serde::Deserialize;

async fn run<T: Send + 'static>(
    op: impl FnOnce(&mut kevy_client::Connection) -> std::io::Result<T> + Send + 'static,
) -> Result<T, StatusCode> {
    tokio::task::spawn_blocking(move || crate::kevy_pool::with_conn(op))
        .await
        .map_err(|_| StatusCode::SERVICE_UNAVAILABLE)?
        .map_err(|err| match err.kind() {
            std::io::ErrorKind::AlreadyExists => StatusCode::CONFLICT,
            std::io::ErrorKind::NotFound => StatusCode::NOT_FOUND,
            std::io::ErrorKind::PermissionDenied => StatusCode::FORBIDDEN,
            std::io::ErrorKind::InvalidInput => StatusCode::UNPROCESSABLE_ENTITY,
            _ => StatusCode::SERVICE_UNAVAILABLE,
        })
}
pub(crate) async fn status(
    Extension(actor): Extension<ManagementAdministrator>,
) -> Result<Json<serde_json::Value>, StatusCode> {
    let mut status = run(handoff::status).await?;
    status["viewer_id"] = actor.id.into();
    Ok(Json(status))
}
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct Offer {
    revision: u64,
    username: String,
    target_id: String,
}
pub(crate) async fn begin(
    _: RecentManagement,
    Extension(actor): Extension<ManagementAdministrator>,
    Json(input): Json<Offer>,
) -> Result<Json<handoff::Offer>, StatusCode> {
    run(move |db| {
        handoff::begin(
            db,
            &actor.id,
            input.revision,
            &input.username,
            &input.target_id,
        )
    })
    .await
    .map(Json)
}
pub(crate) async fn cancel(
    _: RecentManagement,
    Extension(actor): Extension<ManagementAdministrator>,
    Path(id): Path<String>,
) -> Result<StatusCode, StatusCode> {
    run(move |db| handoff::cancel(db, &actor.id, &id))
        .await
        .map(|_| StatusCode::NO_CONTENT)
}
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct Acceptance {
    proof: String,
}
pub(crate) async fn accept(
    _: RecentManagement,
    Extension(actor): Extension<ManagementAdministrator>,
    Path(id): Path<String>,
    Json(input): Json<Acceptance>,
) -> Result<StatusCode, StatusCode> {
    run(move |db| handoff::accept(db, &actor.id, &id, &input.proof))
        .await
        .map(|_| StatusCode::NO_CONTENT)
}
