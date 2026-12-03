//! Mailbox-service credentials are accepted only on explicitly mapped REST
//! operations. Other protocols use their own session resolvers.
use super::*;
use axum::extract::MatchedPath;
use axum::http::Method;
use mailrs_core_sidestate::installation::service_grants::{Action, credentials};

#[derive(Clone)]
pub(crate) struct ServiceCaller {
    pub request_id: uuid::Uuid,
    pub read_content: bool,
    pub send_as: Vec<String>,
    pub service_id: String,
    pub credential_id: String,
    pub grant_id: String,
    pub mailbox_id: String,
}

pub(super) async fn authorize(
    state: &WebState,
    req: &mut Request,
    token: String,
) -> Result<uuid::Uuid, StatusCode> {
    let access = tokio::task::spawn_blocking(move || {
        crate::kevy_pool::with_conn(|db| credentials::resolve(db, &token))
    })
    .await
    .map_err(|_| StatusCode::SERVICE_UNAVAILABLE)?
    .map_err(|e| match e.kind() {
        std::io::ErrorKind::PermissionDenied | std::io::ErrorKind::NotFound => {
            StatusCode::UNAUTHORIZED
        }
        _ => StatusCode::SERVICE_UNAVAILABLE,
    })?;
    let action = match (
        req.method(),
        req.extensions()
            .get::<MatchedPath>()
            .map(MatchedPath::as_str),
    ) {
        (&Method::GET, Some("/api/conversations")) => Action::ListConversations,
        (&Method::GET, Some("/api/conversations/{thread_id}")) => Action::ReadConversation,
        (&Method::POST, Some("/api/mail/send")) => Action::SendMail,
        _ => return Err(StatusCode::FORBIDDEN),
    };
    if !access.grant.actions.contains(&action) {
        return Err(StatusCode::FORBIDDEN);
    }
    check_mailbox_binding(state, &access.address, Some(access.grant.owner)).await?;
    permit_mailbox_request(req, Some(access.grant.owner))?;
    let request_id = uuid::Uuid::new_v4();
    let caller = ServiceCaller {
        request_id,
        read_content: access.grant.actions.contains(&Action::ReadConversation),
        send_as: access.grant.send_as,
        service_id: access.grant.service_id,
        credential_id: access.credential_id,
        grant_id: access.grant.id,
        mailbox_id: access.grant.owner.mailbox_id.0.to_string(),
    };
    if action != Action::SendMail {
        let detail = serde_json::json!({
            "action": action, "request_id": request_id, "credential_id": caller.credential_id,
            "grant_id": caller.grant_id, "resource": req.uri().path()
        });
        crate::handlers::audit::record_required(
            &caller.service_id,
            "service.mail.read",
            &caller.mailbox_id,
            &detail.to_string(),
        )?;
    }
    req.extensions_mut().insert(caller);
    req.extensions_mut().insert(AuthedUser(access.address));
    Ok(request_id)
}
