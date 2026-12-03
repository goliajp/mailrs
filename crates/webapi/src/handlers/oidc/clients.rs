//! OAuth client registration — the admin CRUD behind /admin/oauth-clients.

use axum::Json;
use axum::extract::Extension;
use axum::http::StatusCode;
use serde::{Deserialize, Serialize};

use crate::handlers::kevy_util::with_kevy;
use crate::handlers::{audit, management_login::ManagementAdministrator};

#[derive(Debug, Serialize, Deserialize, Clone)]
pub struct OauthClient {
    pub client_id: String,
    pub name: String,
    pub redirect_uri: String,
    pub scopes: Vec<String>,
    pub created_at: i64,
}

/// GET /api/admin/oauth-clients
pub async fn list_oauth_clients(
    Extension(_operator): Extension<ManagementAdministrator>,
) -> Result<Json<serde_json::Value>, StatusCode> {
    let mut items = with_kevy(|db| {
        let mut items = Vec::new();
        for id in db.smembers(b"oidc:clients:index")? {
            let client_id = String::from_utf8(id).map_err(std::io::Error::other)?;
            let fields = db.hgetall(format!("oidc:client:{client_id}").as_bytes())?;
            if fields.is_empty() {
                // A retired client can still be in the index during deletion.
                continue;
            }
            let field = |name: &[u8]| -> std::io::Result<&str> {
                let raw = fields
                    .chunks_exact(2)
                    .find(|pair| pair[0] == name)
                    .map(|pair| pair[1].as_slice())
                    .unwrap_or_default();
                std::str::from_utf8(raw).map_err(std::io::Error::other)
            };
            items.push(OauthClient {
                client_id,
                name: field(b"name")?.to_owned(),
                redirect_uri: field(b"redirect_uri")?.to_owned(),
                scopes: field(b"scopes")?
                    .split(',')
                    .filter(|s| !s.is_empty())
                    .map(str::to_owned)
                    .collect(),
                created_at: match field(b"created_at")? {
                    "" => 0,
                    raw => raw.parse().map_err(std::io::Error::other)?,
                },
            });
        }
        Ok(items)
    })?;
    items.sort_by(|a, b| a.client_id.cmp(&b.client_id));
    Ok(Json(serde_json::json!({ "items": items })))
}

/// POST /api/admin/oauth-clients — refused.
///
/// `/oauth/authorize` issues a code for the signed-in user without asking
/// them to approve the client. With a client registered, any page the user
/// visits could send them through it and come back holding their identity.
/// Registration stays closed until that approval step exists, so a client
/// cannot be connected to the gap first.
pub async fn create_oauth_client(
    Extension(_operator): Extension<ManagementAdministrator>,
) -> axum::response::Response {
    use axum::response::IntoResponse;
    (
        StatusCode::FORBIDDEN,
        Json(serde_json::json!({
            "error": "oauth_client_registration_closed",
            "detail": "Registering OAuth clients is closed until /oauth/authorize asks the user to approve each client.",
        })),
    )
        .into_response()
}

/// DELETE /api/admin/oauth-clients/{client_id}
pub async fn delete_oauth_client(
    Extension(operator): Extension<ManagementAdministrator>,
    axum::extract::Path(client_id): axum::extract::Path<String>,
) -> Result<StatusCode, StatusCode> {
    audit::record_required(
        &operator.id,
        "oauth_client.delete.requested",
        &client_id,
        "",
    )?;
    let id = client_id.clone();
    with_kevy(move |db| {
        db.del(&[format!("oidc:client:{id}").as_bytes()])?;
        db.srem(b"oidc:clients:index", &[id.as_bytes()])?;
        Ok(())
    })?;
    audit::record(&operator.id, "oauth_client.delete", &client_id, "");
    Ok(StatusCode::NO_CONTENT)
}
