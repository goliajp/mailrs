//! Restoring a deleted account before its purge.

use std::sync::Arc;

use axum::{
    Json,
    extract::{Extension, Path, State},
    http::StatusCode,
    response::IntoResponse,
};
use mailrs_core_api::error::CoreApiError;
use mailrs_core_api::method::admin as wire;

use super::ManagementAdministrator;
use crate::WebState;
use crate::handlers::admin::map_err;

#[derive(Debug, Default, serde::Deserialize)]
pub struct RestoreAccountBody {
    /// Which parked maildir, by the delete time its 409 lists; needed only
    /// for an address deleted more than once.
    #[serde(default)]
    pub parked: Option<String>,
}

/// What the core said when it refused, `{refused, parked}`, as it said it.
fn refusal(message: &str) -> axum::response::Response {
    let body = message
        .split_once(": ")
        .and_then(|(_, json)| serde_json::from_str::<wire::RestoreRefused>(json).ok());
    match body {
        Some(b) => (StatusCode::CONFLICT, Json(b)).into_response(),
        None => StatusCode::CONFLICT.into_response(),
    }
}

/// POST /api/admin/accounts/{address}/restore — a deleted account whose
/// purge has not run, back with its mail, settings and memberships. Requires recent instance administrator authentication. The core writes the `account.restore` audit row, naming
/// the caller; 409 says why it refused and lists the parked maildirs. 200
/// counts the withheld sends put back: `rescheduled` still to go at their
/// time, `returned_as_drafts` whose time passed, back as drafts, unsent.
pub async fn restore_account(
    State(state): State<Arc<WebState>>,
    Extension(operator): Extension<ManagementAdministrator>,
    Path(address): Path<String>,
    body: Option<Json<RestoreAccountBody>>,
) -> Result<axum::response::Response, StatusCode> {
    match restore_mailbox(
        &state,
        &operator,
        &address,
        body.and_then(|Json(b)| b.parked),
    )
    .await
    {
        Ok(back) => Ok(Json(back).into_response()),
        Err(CoreApiError::Conflict(message)) => Ok(refusal(&message)),
        Err(e) => Err(map_err(e)),
    }
}

pub(crate) async fn restore_mailbox(
    state: &WebState,
    operator: &ManagementAdministrator,
    address: &str,
    parked: Option<String>,
) -> Result<wire::RestoreAccountResponse, CoreApiError> {
    let address = address.to_ascii_lowercase();
    crate::handlers::audit::record_required(
        &operator.id,
        "account.restore.requested",
        &address,
        "",
    )
    .map_err(|_| CoreApiError::Unavailable("account restore audit unavailable".into()))?;
    let req = wire::RestoreAccountRequest {
        by: operator.id.clone(),
        parked,
    };
    state.core.restore_account(&address, &req).await
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_refusal_passes_the_cores_reason_on() {
        let res = refusal(r#"restore_account: {"refused":"several_parked","parked":["1","2"]}"#);
        assert_eq!(res.status(), StatusCode::CONFLICT);
        assert_eq!(refusal("restore_account").status(), StatusCode::CONFLICT);
    }
}
