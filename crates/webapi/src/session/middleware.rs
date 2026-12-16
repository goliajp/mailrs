//! The auth middleware every signed-in route runs behind.

use std::sync::Arc;

use axum::extract::Request;
use axum::http::StatusCode;
use axum::middleware::Next;
use axum::response::{IntoResponse, Response};

use super::{
    AGENT_KEY_PREFIX, AgentKey, AgentScopes, MailboxBinding, TokenSource, agent_scopes_allow,
    authorized_session, check_mailbox_binding, confirm, csrf, extract_token_with_source,
    permit_mailbox_request, resolve_agent_key, scopes, service, simplelogin_key,
};
use crate::WebState;
use crate::handlers::conversations::AuthedUser;

/// kevy connection URL env var (matches the monolith's
/// `MAILRS_KEVY_URL`).
const KEVY_URL_ENV: &str = "MAILRS_KEVY_URL";

/// Axum middleware — extracts the session token from cookie, hits kevy,
/// inserts `AuthedUser` extension. Without a network kevy configured every
/// request is refused; there is no header that names a user.
pub async fn session_auth_middleware(
    axum::extract::State(state): axum::extract::State<Arc<WebState>>,
    mut req: Request,
    next: Next,
) -> Result<Response, StatusCode> {
    // no store to resolve a session or key against: nobody is signed in
    if std::env::var(KEVY_URL_ENV).is_err() {
        return Err(StatusCode::UNAUTHORIZED);
    }

    let found = simplelogin_key(&req).or_else(|| extract_token_with_source(req.headers()));
    let (token, token_source) = match found {
        Some(t) => t,
        None => {
            tracing::debug!(reason = "no_token", path = %req.uri().path(), "request rejected");
            return Err(StatusCode::UNAUTHORIZED);
        }
    };

    if token.starts_with("ms_") {
        if token_source != TokenSource::Header
            || !req
                .headers()
                .contains_key(axum::http::header::AUTHORIZATION)
        {
            return Err(StatusCode::UNAUTHORIZED);
        }
        let request_id = service::authorize(&state, &mut req, token).await?;
        let mut response = next.run(req).await;
        response.headers_mut().insert(
            "x-request-id",
            request_id
                .to_string()
                .parse()
                .expect("UUID is a valid HTTP header"),
        );
        return Ok(response);
    }

    // agent API key (mk_…) — machine callers with no browser session
    if token.starts_with(AGENT_KEY_PREFIX) {
        use mailrs_auth_guard::events::{Channel, Credential, LoginEvent, Outcome};
        let crate::login_guard::ClientIp(source) =
            crate::login_guard::ClientIp::of(req.headers(), req.extensions());
        // the prefix the key list shows, never the key
        let key_id: String = token.chars().take(8).collect();
        let guard = &*crate::login_guard::GUARD;
        let auth = match resolve_agent_key(token).await {
            Some(a) => a,
            None => {
                let event = LoginEvent::new(
                    Channel::ApiKey,
                    Credential::ApiKey,
                    source,
                    "",
                    Outcome::BadPassword,
                );
                guard.record(event.with_key(&key_id)).await;
                return Err(StatusCode::UNAUTHORIZED);
            }
        };
        check_mailbox_binding(&state, &auth.user, auth.identity).await?;
        let event = LoginEvent::new(
            Channel::ApiKey,
            Credential::ApiKey,
            source,
            &auth.user,
            Outcome::Ok,
        );
        guard.record(event.with_key(&key_id)).await;
        if !agent_scopes_allow(&auth.scopes, req.method(), req.uri().path()) {
            tracing::debug!(
                reason = "agent_key_scope",
                user = %auth.user,
                scopes = ?auth.scopes,
                method = %req.method(),
                path = %req.uri().path(),
                "agent key denied by scopes"
            );
            if scopes::requires_personal_session(req.uri().path()) {
                return Ok(confirm::Refusal::AgentKeyNotAllowed.into_response());
            }
            return Err(StatusCode::FORBIDDEN);
        }
        req.extensions_mut()
            .insert(crate::handlers::conversations::AuthedDisplayName::default());
        if let Some(id) = auth.key_id {
            req.extensions_mut().insert(AgentKey {
                id,
                prefix: key_id,
                source,
            });
        }
        permit_mailbox_request(&req, auth.identity)?;
        req.extensions_mut().insert(MailboxBinding(auth.identity));
        req.extensions_mut().insert(AuthedUser(auth.user));
        req.extensions_mut().insert(AgentScopes(auth.scopes));
        return Ok(next.run(req).await);
    }

    let session = authorized_session(&state, token.clone()).await?;
    permit_mailbox_request(&req, session.identity)?;
    let by_cookie = token_source == TokenSource::Cookie;
    // the token cookie is (re)issued whenever it is missing, refusals
    // included, so a session from before CSRF checks gets one on first use
    let issue_cookie = by_cookie && !csrf::has_cookie(req.headers(), &token);
    if by_cookie {
        let cfg = csrf::config();
        if let Err(v) = csrf::check(req.method(), req.headers(), &token, &cfg.origins) {
            // what was missing or wrong, never a value
            tracing::warn!(
                violation = v.code(),
                method = %req.method(),
                path = %req.uri().path(),
                enforced = cfg.mode == csrf::Mode::Enforce,
                "csrf"
            );
            if cfg.mode == csrf::Mode::Enforce {
                let mut resp = (
                    StatusCode::FORBIDDEN,
                    axum::Json(serde_json::json!({ "error": v.code() })),
                )
                    .into_response();
                if issue_cookie {
                    resp.headers_mut()
                        .append(axum::http::header::SET_COOKIE, csrf::set_cookie(&token));
                }
                return Ok(resp);
            }
        }
    }

    req.extensions_mut()
        .insert(crate::handlers::conversations::AuthedDisplayName(
            session.display_name.clone(),
        ));
    req.extensions_mut()
        .insert(MailboxBinding(session.identity));
    req.extensions_mut().insert(AuthedUser(session.address));
    req.extensions_mut().insert(AgentScopes::default());
    req.extensions_mut().insert(confirm::SessionRef(
        mailrs_core_sidestate::keys::session::session_ref(&token),
    ));
    let mut resp = next.run(req).await;
    if issue_cookie {
        resp.headers_mut()
            .append(axum::http::header::SET_COOKIE, csrf::set_cookie(&token));
    }
    Ok(resp)
}
