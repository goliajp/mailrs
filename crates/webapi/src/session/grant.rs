//! What signed a long-lived connection in, so it can be asked again.
//!
//! A request is authenticated once; a WebSocket can stay open for days.
//! Every [`RECHECK`] the connection asks whether what let it in still
//! would: the session still exists (signing out, a password change and a
//! revocation all delete it), the agent key is not revoked, the app
//! password is still listed, the account password is the one it signed in
//! with, and the account is still there and active. A connection that
//! fails is closed, so a revoked credential stops reading mail within
//! `RECHECK` plus one check.
//!
use std::time::Duration;

use axum::http::HeaderMap;
use mailrs_core_api::method::admin::AccountIdentity;
use sha2::{Digest, Sha256};

use crate::WebState;

/// How often an open connection checks its credential.
pub const RECHECK: Duration = Duration::from_secs(5);

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Grant {
    /// Storage key for a web session (contains only its token hash).
    Session(String),
    /// Hashed bearer index and the grants at the time of authentication.
    AgentKey {
        index: String,
        id: i64,
        scopes: Vec<String>,
    },
    /// An app password, by its id.
    AppPassword {
        id: String,
        identity: Option<AccountIdentity>,
    },
    /// The account password, by a fingerprint of its stored hash.
    Password {
        hash: [u8; 32],
        identity: Option<AccountIdentity>,
    },
}

/// The account a connection serves and what let it in.
#[derive(Debug, Clone)]
pub struct Held {
    pub user: String,
    pub grant: Grant,
}

/// JMAP accepts both Basic authentication and mailbox bearer credentials.
impl<S: Send + Sync> axum::extract::FromRequestParts<S> for Held {
    type Rejection = axum::http::StatusCode;

    async fn from_request_parts(
        parts: &mut axum::http::request::Parts,
        _: &S,
    ) -> Result<Self, Self::Rejection> {
        use crate::handlers::conversations::AuthedUser;
        use axum::http::StatusCode;
        if let Some(held) = parts.extensions.get::<Held>() {
            return Ok(held.clone());
        }
        let user = parts
            .extensions
            .get::<AuthedUser>()
            .ok_or(StatusCode::UNAUTHORIZED)?;
        let agent = parts
            .extensions
            .get::<super::AgentKey>()
            .zip(parts.extensions.get::<super::AgentScopes>())
            .map(|(key, scopes)| (key.id, scopes.0.as_slice()));
        Self::from_headers(&user.0, &parts.headers, agent).ok_or(StatusCode::UNAUTHORIZED)
    }
}

pub fn fingerprint(password_hash: &str) -> [u8; 32] {
    Sha256::digest(password_hash.as_bytes()).into()
}

impl Held {
    /// A request signed in with a session or agent key token, from its
    /// headers (the `Authorization` header or the session cookie; never
    /// the URL).
    pub fn from_headers(
        user: &str,
        headers: &HeaderMap,
        agent: Option<(i64, &[String])>,
    ) -> Option<Held> {
        let (token, _) = super::extract_token_with_source(headers)?;
        let grant = match (token.starts_with(super::AGENT_KEY_PREFIX), agent) {
            (true, Some((id, scopes))) => Grant::AgentKey {
                index: crate::agent_key_index::index_key(&token),
                id,
                scopes: scopes.to_vec(),
            },
            (false, None) => {
                Grant::Session(mailrs_core_sidestate::keys::session::session_key(&token))
            }
            _ => return None,
        };
        Some(Held {
            user: user.to_ascii_lowercase(),
            grant,
        })
    }

    /// Request frames run the same JMAP methods as an HTTP POST. Push-only
    /// access through a GET upgrade does not authorize those methods.
    pub(crate) fn allows_jmap_request(&self) -> bool {
        match &self.grant {
            Grant::AgentKey { scopes, .. } => {
                super::scopes::agent_scopes_allow(scopes, &axum::http::Method::POST, "/jmap/api/")
            }
            _ => true,
        }
    }

    /// Whether this connection may stay open.
    pub async fn still_valid(&self, state: &WebState) -> bool {
        match &self.grant {
            Grant::Session(key) => {
                let key = key.clone();
                let current = tokio::task::spawn_blocking(move || {
                    crate::kevy_pool::with_conn(|db| Ok(db.get(key.as_bytes())?))
                })
                .await
                .ok()
                .and_then(Result::ok)
                .flatten();
                let Some(session) =
                    current.and_then(|raw| serde_json::from_slice::<super::SessionBlob>(&raw).ok())
                else {
                    return false;
                };
                session.address.eq_ignore_ascii_case(&self.user)
                    && super::permit_mailbox_action(session.identity, "mail.read").is_ok()
                    && session.check_principal(state).await.is_ok()
            }
            Grant::AgentKey { index, id, scopes } => {
                let Some(auth) = super::resolve_agent_index(index.clone(), false).await else {
                    return false;
                };
                auth.key_id == Some(*id)
                    && auth.user.eq_ignore_ascii_case(&self.user)
                    && auth.scopes == *scopes
                    && super::permit_mailbox_action(auth.identity, "mail.read").is_ok()
                    && super::check_mailbox_binding(state, &self.user, auth.identity)
                        .await
                        .is_ok()
            }
            Grant::AppPassword { id, identity } => {
                if super::permit_mailbox_action(*identity, "mail.read").is_err()
                    || super::check_mailbox_binding(state, &self.user, *identity)
                        .await
                        .is_err()
                {
                    return false;
                }
                let (user, id) = (self.user.clone(), id.clone());
                let owner = identity.map(|id| id.credential_owner());
                crate::handlers::kevy_util::with_kevy(move |c| {
                    mailrs_auth_guard::app_passwords::is_registered_for(c, &user, &id, owner)
                })
                .unwrap_or(false)
            }
            Grant::Password { hash, identity } => {
                use mailrs_auth_guard::app_passwords::{allows_account_password, default_policy};
                if super::permit_mailbox_action(*identity, "mail.read").is_err() {
                    return false;
                }
                let Ok(default) = default_policy() else {
                    return false;
                };
                let user = self.user.clone();
                crate::handlers::kevy_util::with_kevy(move |c| {
                    allows_account_password(c, &user, default)
                })
                .unwrap_or(false)
                    && state
                        .core
                        .get_account_with_hash(&self.user)
                        .await
                        .is_ok_and(|account| {
                            account.public.active
                                && account.public.identity == *identity
                                && fingerprint(account.password_hash.as_deref().unwrap_or_default())
                                    == *hash
                        })
            }
        }
    }
}

/// Recheck before forwarding data and while idle. Observing a stream never
/// renews a mailbox session or updates a key's last-use timestamp.
pub(crate) fn guard_stream(
    response: axum::response::Response,
    observer: Held,
    state: std::sync::Arc<crate::WebState>,
) -> axum::response::Response {
    use axum::body::Body;
    use futures_util::{StreamExt, stream};
    let (parts, body) = response.into_parts();
    let guarded = stream::unfold(
        (body.into_data_stream(), observer, state),
        |(mut body, observer, state)| async move {
            loop {
                tokio::select! {
                    chunk = body.next() => {
                        let chunk = chunk?;
                        if !observer.still_valid(&state).await { return None; }
                        return Some((chunk, (body, observer, state)));
                    }
                    _ = tokio::time::sleep(RECHECK) => {
                        if !observer.still_valid(&state).await { return None; }
                    }
                }
            }
        },
    );
    axum::response::Response::from_parts(parts, Body::from_stream(guarded))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_token_comes_from_the_header_or_the_cookie_and_names_its_kind() {
        let mut h = HeaderMap::new();
        h.insert("authorization", "Bearer mk_abc".parse().unwrap());
        assert_eq!(
            Held::from_headers("A@x.test", &h, Some((1, &[])))
                .unwrap()
                .grant,
            Grant::AgentKey {
                index: crate::agent_key_index::index_key("mk_abc"),
                id: 1,
                scopes: vec![]
            }
        );
        let mut h = HeaderMap::new();
        h.insert("cookie", "mailrs_session=s1".parse().unwrap());
        let held = Held::from_headers("a@x.test", &h, None).unwrap();
        assert_eq!(
            held.grant,
            Grant::Session(mailrs_core_sidestate::keys::session::session_key("s1"))
        );
        assert!(Held::from_headers("a@x.test", &HeaderMap::new(), None).is_none());
        assert_ne!(fingerprint("$argon2id$a"), fingerprint("$argon2id$b"));
    }
}
