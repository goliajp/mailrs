//! Instance administrators register service principals independently of mailbox grants.
use super::{ManagementAdministrator, store};
use axum::{Extension, Json, extract::Path, http::StatusCode};
use mailrs_core_sidestate::installation::services;
use serde::Deserialize;
use serde_json::{Value, json};
use uuid::Uuid;

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct Create {
    name: String,
}

pub(crate) async fn list(
    Extension(actor): Extension<ManagementAdministrator>,
) -> Result<Json<Value>, StatusCode> {
    store(move |db| Ok(Json(json!({"items": services::list(db,&actor)?})))).await
}

pub(crate) async fn create(
    Extension(actor): Extension<ManagementAdministrator>,
    Path(id): Path<Uuid>,
    Json(body): Json<Create>,
) -> Result<(StatusCode, Json<services::Service>), StatusCode> {
    let name = body.name.trim();
    if id.get_version_num() != 4
        || id.get_variant() != uuid::Variant::RFC4122
        || name.is_empty()
        || name.chars().count() > 80
        || name.chars().any(char::is_control)
    {
        return Err(StatusCode::UNPROCESSABLE_ENTITY);
    }
    let name = name.to_owned();
    let (service, created) =
        store(move |db| services::create(db, &actor, &id.to_string(), &name)).await?;
    Ok((
        if created {
            StatusCode::CREATED
        } else {
            StatusCode::OK
        },
        Json(service),
    ))
}

pub(crate) async fn retire(
    Extension(actor): Extension<ManagementAdministrator>,
    Path(id): Path<Uuid>,
) -> Result<StatusCode, StatusCode> {
    if store(move |db| services::retire(db, &actor, &id.to_string())).await? {
        Ok(StatusCode::NO_CONTENT)
    } else {
        Err(StatusCode::NOT_FOUND)
    }
}
