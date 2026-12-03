//! Login for CalDAV and CardDAV clients.
//!
//! Calendar and address-book clients send `Authorization: Basic` on every
//! request and only send it after a 401 carrying a `WWW-Authenticate`
//! challenge; a session cookie or bearer token is nothing they can obtain.
//! A session or bearer still works here, so the web client reaches `/dav`
//! the way it reaches everything else.
//!
//! Like IMAP, a Basic login is the account password alone: an account with
//! a second factor enrolled is not asked for it here.

use std::sync::Arc;

use axum::extract::{Request, State};
use axum::http::{HeaderMap, HeaderValue, StatusCode, header};
use axum::middleware::Next;
use axum::response::{IntoResponse, Response};
use base64::Engine as _;
use mailrs_auth_guard::events::{Channel, Credential, LoginEvent, Outcome};
use mailrs_auth_guard::login::{ProtocolCheck, Verdict};

use crate::WebState;
use crate::handlers::conversations::{AuthedDisplayName, AuthedUser};
use crate::login_guard::ClientIp;
use crate::session::AgentScopes;
use crate::session::grant::{Grant, Held, fingerprint};

const CHALLENGE: &str = "Basic realm=\"mailrs\", charset=\"UTF-8\"";

pub async fn dav_auth_middleware(
    State(state): State<Arc<WebState>>,
    req: Request,
    next: Next,
) -> Response {
    basic_or_session(state, Channel::Dav, req, next).await
}

/// An app password (or, where the account allows it, the account
/// password) over HTTP Basic, under the same lockout as every other way
/// in; without Basic, the session or bearer the rest of the API takes.
pub(crate) async fn basic_or_session(
    state: Arc<WebState>,
    channel: Channel,
    mut req: Request,
    next: Next,
) -> Response {
    let Some(credentials) = basic_credentials(req.headers()) else {
        return match crate::session::session_auth_middleware(State(state), req, next).await {
            Ok(resp) => resp,
            Err(StatusCode::UNAUTHORIZED) => challenge(),
            Err(status) => status.into_response(),
        };
    };
    let Some((address, password)) = credentials else {
        return challenge();
    };
    let ClientIp(source) = ClientIp::of(req.headers(), req.extensions());
    let guard = &*crate::login_guard::GUARD;
    let (verdict, account_lock) = guard.password_gate(source, &address).await;
    if verdict == Verdict::Unavailable {
        return axum::http::StatusCode::SERVICE_UNAVAILABLE.into_response();
    }
    if let Verdict::Locked { .. } = verdict {
        guard
            .record(LoginEvent::new(
                channel,
                Credential::Password,
                source,
                &address,
                Outcome::Locked,
            ))
            .await;
        return crate::login_guard::locked_response(verdict);
    }
    let event = |credential, result| LoginEvent::new(channel, credential, source, &address, result);
    match guard.protocol_password(&address, &password).await {
        ProtocolCheck::AppPassword(id, owner) => {
            let identity = match crate::session::active_principal(&state, &address).await {
                Ok(identity) if identity.map(|id| id.credential_owner()) == owner => identity,
                Ok(_) | Err(StatusCode::UNAUTHORIZED) => {
                    guard.failed(source, &address).await;
                    guard
                        .record(event(Credential::AppPassword, Outcome::BadPassword))
                        .await;
                    return challenge();
                }
                Err(status) => return status.into_response(),
            };
            if matches!(channel, Channel::Jmap)
                && let Err(status) = crate::session::permit_mailbox_action(identity, "mail.read")
            {
                return status.into_response();
            }
            guard.app_succeeded(source, &address).await;
            let mut e = event(Credential::AppPassword, Outcome::Ok);
            e.key_id = Some(id.clone());
            guard.record(e).await;
            req.extensions_mut().insert(AuthedDisplayName::default());
            let user = address.trim().to_ascii_lowercase();
            req.extensions_mut().insert(Held {
                user: user.clone(),
                grant: Grant::AppPassword { id, identity },
            });
            req.extensions_mut().insert(AuthedUser(user));
            req.extensions_mut().insert(AgentScopes::default());
            return next.run(req).await;
        }
        ProtocolCheck::AppOnly => {
            guard.failed(source, &address).await;
            guard
                .record(event(Credential::AppPassword, Outcome::BadPassword))
                .await;
            let mut resp = challenge();
            *resp.body_mut() =
                axum::body::Body::from(mailrs_auth_guard::password::app_only_notice());
            return resp;
        }
        ProtocolCheck::Unavailable => return StatusCode::SERVICE_UNAVAILABLE.into_response(),
        ProtocolCheck::TryAccountPassword if account_lock > 0 => {
            let verdict = Verdict::Locked {
                retry_after_secs: account_lock,
            };
            guard
                .record(event(Credential::Password, Outcome::Locked))
                .await;
            return crate::login_guard::locked_response(verdict);
        }
        ProtocolCheck::TryAccountPassword => {}
    }
    match crate::handlers::auth::password::verify(&state, &address, &password).await {
        Ok(Some(acct)) => {
            if matches!(channel, Channel::Jmap)
                && let Err(status) =
                    crate::session::permit_mailbox_action(acct.public.identity, "mail.read")
            {
                return status.into_response();
            }
            guard.succeeded(source, &address).await;
            guard.record(event(Credential::Password, Outcome::Ok)).await;
            req.extensions_mut().insert(AuthedDisplayName::default());
            req.extensions_mut().insert(Held {
                user: acct.public.address.to_ascii_lowercase(),
                grant: Grant::Password {
                    hash: fingerprint(acct.password_hash.as_deref().unwrap_or_default()),
                    identity: acct.public.identity,
                },
            });
            req.extensions_mut().insert(AuthedUser(acct.public.address));
            req.extensions_mut().insert(AgentScopes::default());
            next.run(req).await
        }
        Ok(None) => {
            guard.failed(source, &address).await;
            guard
                .record(event(Credential::Password, Outcome::BadPassword))
                .await;
            challenge()
        }
        Err(status) => status.into_response(),
    }
}

pub(crate) fn challenge() -> Response {
    let mut resp = StatusCode::UNAUTHORIZED.into_response();
    resp.headers_mut().insert(
        header::WWW_AUTHENTICATE,
        HeaderValue::from_static(CHALLENGE),
    );
    resp
}

/// `None` when the request carries no Basic credentials, `Some(None)` when
/// it carries a Basic header that does not decode to `user:password`.
pub(crate) fn basic_credentials(headers: &HeaderMap) -> Option<Option<(String, String)>> {
    let raw = headers.get(header::AUTHORIZATION)?.to_str().ok()?;
    let encoded = raw.strip_prefix("Basic ")?;
    let decoded = base64::engine::general_purpose::STANDARD
        .decode(encoded.trim())
        .ok()
        .and_then(|b| String::from_utf8(b).ok());
    Some(decoded.and_then(|s| {
        let (user, pass) = s.split_once(':')?;
        Some((user.trim().to_string(), pass.to_string()))
    }))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn with_auth(value: &str) -> HeaderMap {
        let mut h = HeaderMap::new();
        h.insert(header::AUTHORIZATION, HeaderValue::from_str(value).unwrap());
        h
    }

    #[test]
    fn basic_credentials_decode() {
        // "alice@x.test:p:ss" — the password may contain a colon
        let h = with_auth("Basic YWxpY2VAeC50ZXN0OnA6c3M=");
        assert_eq!(
            basic_credentials(&h),
            Some(Some(("alice@x.test".into(), "p:ss".into())))
        );
        assert_eq!(basic_credentials(&with_auth("Basic !!!")), Some(None));
        assert_eq!(basic_credentials(&with_auth("Bearer abc")), None);
        assert_eq!(basic_credentials(&HeaderMap::new()), None);
    }
}
