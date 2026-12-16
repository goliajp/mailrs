//! Session resolution against the shared kevy-server.
//!
//! The `mailrs_session` blob (same shape the monolith wrote) is JSON:
//!
//! ```json
//! {
//!   "address": "user@x.com",
//!   "display_name": "User",
//!   "permissions": { ... },
//!   "created_at_unix": 1700000000
//! }
//! ```
//!
//! Key shape: `session:<token>`. TTL 7 days. The exact same shape so a
//! webapi binary can read sessions created by the existing monolith
//! during the cutover window.

use axum::extract::Request;
use axum::http::{HeaderMap, StatusCode};
use serde::Deserialize;

use crate::WebState;
use crate::handlers::conversations::AuthedUser;

mod agent_key;
pub mod confirm;
pub mod csrf;
pub mod grant;
mod legacy;
mod middleware;
mod scopes;
pub(crate) mod service;
mod token;
use agent_key::{resolve_agent_index, resolve_agent_key};
use legacy::move_legacy_session;
pub use middleware::session_auth_middleware;
use scopes::agent_scopes_allow;
pub use scopes::{
    AgentScopes, is_known_scope, masked_only, mock_ns_restriction, send_only, validate_agent_scopes,
};
pub use token::TokenSource;
pub(crate) use token::session_token;
use token::{extract_token, extract_token_with_source, simplelogin_key};

use mailrs_core_api::method::admin::AccountIdentity;

/// The mailbox generation that authenticated the request (also carried by
/// credentials minted from that request). None belongs to an unmapped account.
#[derive(Clone, Copy)]
pub struct MailboxBinding(pub(crate) Option<AccountIdentity>);

/// `session:<token>` blob — fields webapi reads. `permissions` is
/// already serialized by the monolith but we only need the address +
/// display_name here; permissions are re-fetched via core_client.
#[derive(Debug, Deserialize)]
struct SessionBlob {
    #[serde(default)]
    identity: Option<AccountIdentity>,
    address: String,
    #[serde(default)]
    display_name: String,
}

use mailrs_core_sidestate::keys::session::session_key;

/// Agent API keys (`mk_…`, created via POST /api/agent/keys) are an
/// alternative bearer credential for machine callers. The secret index
/// (`agent_key_index`, by the key's hash) stores `{"user":…,"id":…}`; the key is live
/// only while its record still exists in the `agent:keys:<user>` hash,
/// so deletion revokes immediately even though the index lingers.
pub(crate) const AGENT_KEY_PREFIX: &str = "mk_";

/// An authenticated caller: owner + its (possibly empty) scope set. A
/// browser session always carries empty scopes.
pub struct AgentAuth {
    pub(crate) identity: Option<AccountIdentity>,
    pub user: String,
    pub scopes: Vec<String>,
    /// The key's id in its owner's `agent:keys:` hash; `None` for a
    /// browser session.
    pub key_id: Option<i64>,
    /// The session's hash; `None` for an agent key.
    pub session: Option<confirm::SessionRef>,
}

/// The agent key a request came in with, next to `AuthedUser`. Absent for
/// a browser session.
#[derive(Debug, Clone)]
pub struct AgentKey {
    pub id: i64,
    /// What the key list shows, never the key.
    pub prefix: String,
    pub source: std::net::IpAddr,
}

/// The signed-in browser session's address, or `None`. An agent key does
/// not count: what asks this (linking a sign-in method) would turn a key
/// into a way to sign in as its owner.
pub async fn resolve_session_user_from_headers(
    state: &WebState,
    headers: &HeaderMap,
) -> Option<(String, confirm::SessionRef)> {
    let token = extract_token(headers)?;
    if token.starts_with(AGENT_KEY_PREFIX) {
        return None;
    }
    let session = confirm::SessionRef(mailrs_core_sidestate::keys::session::session_ref(&token));
    authorized_session(state, token)
        .await
        .ok()
        .map(|s| (s.address, session))
}

/// The signed-in browser session behind a request that the auth middleware
/// does not cover, such as a WebSocket upgrade. Same token sources as the
/// middleware; a browser sends the session cookie on a same-origin upgrade,
/// so nothing has to be put in the URL. Agent keys do not count.
pub async fn resolve_session_user(
    state: &WebState,
    headers: &HeaderMap,
) -> Result<(String, TokenSource), StatusCode> {
    let (token, source) = extract_token_with_source(headers).ok_or(StatusCode::UNAUTHORIZED)?;
    if token.starts_with(AGENT_KEY_PREFIX) {
        return Err(StatusCode::UNAUTHORIZED);
    }
    authorized_session(state, token)
        .await
        .map(|s| (s.address, source))
}

/// The check every WebSocket upgrade makes. An upgrade is a GET, so the
/// CSRF token does not apply; one the cookie authenticates must instead
/// name one of our web origins. A browser always sends `Origin` on an
/// upgrade, so one that sends none is not a browser and should use a
/// bearer token.
pub fn websocket_origin_ok(headers: &HeaderMap, source: TokenSource) -> bool {
    if source != TokenSource::Cookie {
        return true;
    }
    csrf::origin_ok(headers, &csrf::config().origins) == Some(true)
}

/// The caller behind a session or an agent key, with the key's scopes;
/// the MCP handler uses it to populate its per-session task-local. Only an
/// `Authorization` header counts: no browser page uses MCP, and a cookie
/// would let any page the user visits call it.
pub async fn resolve_auth_from_headers(
    state: &WebState,
    headers: &HeaderMap,
) -> Result<Option<AgentAuth>, StatusCode> {
    let Some((token, source)) = extract_token_with_source(headers) else {
        return Ok(None);
    };
    if source != TokenSource::Header {
        return Ok(None);
    }
    if token.starts_with(AGENT_KEY_PREFIX) {
        let auth = resolve_agent_key(token).await;
        if let Some(auth) = &auth {
            check_mailbox_binding(state, &auth.user, auth.identity).await?;
            permit_mailbox_action(auth.identity, "mail.read")?;
        }
        return Ok(auth);
    }
    let session = authorized_session(state, token.clone()).await?;
    permit_mailbox_action(session.identity, "mail.read")?;
    Ok(Some(AgentAuth {
        identity: session.identity,
        user: session.address,
        scopes: Vec::new(),
        key_id: None,
        session: Some(confirm::SessionRef(
            mailrs_core_sidestate::keys::session::session_ref(&token),
        )),
    }))
}

/// Kevy TTL applied to the session key on every authenticated hit —
/// sliding-window auth so a user actively using the app doesn't get
/// logged out mid-session. Matches the cookie's Max-Age.
pub(crate) const SESSION_TTL_SECS: u64 = 7 * 24 * 3600;

/// Look up the session in kevy. Runs the blocking kevy-client call on a
/// dedicated blocking thread so the axum runtime isn't pinned. On hit,
/// renews the kevy TTL to `SESSION_TTL_SECS`.
async fn resolve_session(token: String) -> Option<SessionBlob> {
    // Pooled, and this is the one that mattered most: it is the per-request
    // cost on **every authenticated call** in the API. Reading one session key
    // used to open a TCP connection to the shared store, and most callers of
    // the old `with_kevy` copies also spawned an OS thread to do it on.
    // `crate::kevy_pool` keeps eight connections and round-robins them.
    let raw = tokio::task::spawn_blocking(move || -> std::io::Result<Option<Vec<u8>>> {
        crate::kevy_pool::with_conn(move |client| {
            let key = session_key(&token);
            if let Some(bytes) = renew_session(client, key.as_bytes())? {
                return Ok(Some(bytes));
            }
            move_legacy_session(client, &token)
        })
    })
    .await
    .ok()?
    .ok()??;
    serde_json::from_slice::<SessionBlob>(&raw).ok()
}

/// GETEX renews only a live credential. In particular, refreshing last use
/// cannot write an old session back after another connection has revoked it.
fn renew_session(
    client: &mut kevy_client::Connection,
    key: &[u8],
) -> std::io::Result<Option<Vec<u8>>> {
    use kevy_client::{Connection, Reply};
    if let Connection::Embedded(store) = client {
        return Ok(store.getex(key, std::time::Duration::from_secs(SESSION_TTL_SECS))?);
    }
    let ttl = SESSION_TTL_SECS.to_string();
    match client
        .pipeline(|p| {
            p.cmd(&[b"GETEX", key, b"EX", ttl.as_bytes()]);
        })?
        .pop()
    {
        Some(Reply::Bulk(bytes)) => Ok(Some(bytes)),
        Some(Reply::Nil) => Ok(None),
        _ => Err(std::io::Error::other("session refresh failed")),
    }
}

async fn authorized_session(state: &WebState, token: String) -> Result<SessionBlob, StatusCode> {
    let session = resolve_session(token)
        .await
        .ok_or(StatusCode::UNAUTHORIZED)?;
    session.check_principal(state).await?;
    Ok(session)
}

impl SessionBlob {
    async fn check_principal(&self, state: &WebState) -> Result<(), StatusCode> {
        check_mailbox_binding(state, &self.address, self.identity).await
    }
}

/// Mail access is checked against the authenticated mailbox incarnation at use time.
pub(crate) fn permit_mailbox_action(
    identity: Option<AccountIdentity>,
    permission: &str,
) -> Result<(), StatusCode> {
    let Some(identity) = identity else {
        return Ok(());
    };
    let settings = crate::handlers::kevy_util::with_kevy(|db| {
        mailrs_core_sidestate::families::mailbox_overrides::load(db, identity)
    })
    .map_err(|_| StatusCode::SERVICE_UNAVAILABLE)?;
    if settings.denies(permission) {
        Err(StatusCode::FORBIDDEN)
    } else {
        Ok(())
    }
}

fn permit_mailbox_request(
    req: &Request,
    identity: Option<AccountIdentity>,
) -> Result<(), StatusCode> {
    let path = req.uri().path();
    if path.starts_with("/api/auth/") || path == "/dav" || path.starts_with("/dav/") {
        return Ok(());
    }
    let send = req.method() == axum::http::Method::POST
        && matches!(path, "/api/mail/send" | "/api/mail/send-multipart");
    permit_mailbox_action(identity, if send { "mail.send" } else { "mail.read" })
}

async fn check_mailbox_binding(
    state: &WebState,
    address: &str,
    identity: Option<AccountIdentity>,
) -> Result<(), StatusCode> {
    if active_principal(state, address).await? == identity {
        Ok(())
    } else {
        Err(StatusCode::UNAUTHORIZED)
    }
}

pub(crate) async fn active_principal(
    state: &WebState,
    address: &str,
) -> Result<Option<AccountIdentity>, StatusCode> {
    use mailrs_core_api::error::CoreApiError;
    match state.core.login_principal(address).await {
        Ok(principal) if principal.active => Ok(principal.identity),
        Ok(_) | Err(CoreApiError::NotFound(_) | CoreApiError::Forbidden) => {
            Err(StatusCode::UNAUTHORIZED)
        }
        Err(_) => Err(StatusCode::SERVICE_UNAVAILABLE),
    }
}

#[cfg(test)]
mod tests {
    use mailrs_core_sidestate::keys::session::{
        by_addr_key, legacy_session_key, session_key_by_ref, session_ref,
    };

    const OWNER: &str = "a@x.test";

    /// A session as a release before hashing left it, on its own store.
    fn legacy(name: &str, token: &str) -> kevy_client::Connection {
        let mut c =
            kevy_client::Connection::connect(&format!("mem://session-move-{name}")).unwrap();
        c.set(
            legacy_session_key(token).as_bytes(),
            br#"{"address":"a@x.test","display_name":""}"#,
        )
        .unwrap();
        c.sadd(by_addr_key(OWNER).as_bytes(), &[token.as_bytes()])
            .unwrap();
        c
    }

    /// Nothing under any name the session could have, and a later request
    /// does not find it either.
    fn gone(c: &mut kevy_client::Connection, token: &str) {
        for key in [session_key(token), legacy_session_key(token)] {
            assert_eq!(c.exists(&[key.as_bytes()]).unwrap(), 0, "{key} is back");
        }
        assert!(super::move_legacy_session(c, token).unwrap().is_none());
    }

    #[test]
    fn a_logout_before_the_copy_is_written_stays_a_logout() {
        let t = "1".repeat(64);
        let mut c = legacy("logout-before-write", &t);
        let bytes = c.get(legacy_session_key(&t).as_bytes()).unwrap().unwrap();
        crate::handlers::auth::end_session(&mut c, &t).unwrap();
        super::legacy::write_moved(&mut c, &t, &bytes).unwrap();
        assert!(
            super::legacy::settle_move(&mut c, &t, bytes)
                .unwrap()
                .is_none()
        );
        gone(&mut c, &t);
    }

    #[test]
    fn a_logout_after_the_copy_is_written_stays_a_logout() {
        let t = "2".repeat(64);
        let mut c = legacy("logout-after-write", &t);
        let bytes = c.get(legacy_session_key(&t).as_bytes()).unwrap().unwrap();
        super::legacy::write_moved(&mut c, &t, &bytes).unwrap();
        crate::handlers::auth::end_session(&mut c, &t).unwrap();
        assert!(
            super::legacy::settle_move(&mut c, &t, bytes)
                .unwrap()
                .is_none()
        );
        gone(&mut c, &t);
    }

    #[test]
    fn a_revocation_after_the_copy_is_written_stays_a_revocation() {
        let t = "3".repeat(64);
        let mut c = legacy("revoke-after-write", &t);
        let bytes = c.get(legacy_session_key(&t).as_bytes()).unwrap().unwrap();
        super::legacy::write_moved(&mut c, &t, &bytes).unwrap();
        crate::handlers::auth::revoke_sessions(&mut c, OWNER).unwrap();
        assert!(
            super::legacy::settle_move(&mut c, &t, bytes)
                .unwrap()
                .is_none()
        );
        gone(&mut c, &t);
    }

    /// The rest of the move is three writes: the hash joins the index, the
    /// old key goes, the token leaves the index. A revocation after either
    /// of the first two still finds the session.
    #[test]
    fn a_revocation_during_the_index_swap_finds_the_session() {
        for (n, old_key_dropped) in [(4, false), (5, true)] {
            let t = n.to_string().repeat(64);
            let mut c = legacy(&format!("revoke-during-swap-{n}"), &t);
            let bytes = c.get(legacy_session_key(&t).as_bytes()).unwrap().unwrap();
            super::legacy::write_moved(&mut c, &t, &bytes).unwrap();
            c.sadd(by_addr_key(OWNER).as_bytes(), &[session_ref(&t).as_bytes()])
                .unwrap();
            if old_key_dropped {
                c.del(&[legacy_session_key(&t).as_bytes()]).unwrap();
            }
            crate::handlers::auth::revoke_sessions(&mut c, OWNER).unwrap();
            assert_eq!(
                c.exists(&[session_key_by_ref(&session_ref(&t)).as_bytes()])
                    .unwrap(),
                0
            );
            gone(&mut c, &t);
        }
    }

    #[test]
    fn an_undisturbed_move_keeps_the_session() {
        let t = "6".repeat(64);
        let mut c = legacy("undisturbed", &t);
        assert!(super::move_legacy_session(&mut c, &t).unwrap().is_some());
        assert_eq!(c.exists(&[session_key(&t).as_bytes()]).unwrap(), 1);
        assert_eq!(c.exists(&[legacy_session_key(&t).as_bytes()]).unwrap(), 0);
    }

    use super::*;
    use axum::http::HeaderValue;

    fn h(cookie: &str) -> HeaderMap {
        let mut m = HeaderMap::new();
        m.insert(
            axum::http::header::COOKIE,
            HeaderValue::from_str(cookie).unwrap(),
        );
        m
    }

    #[test]
    fn parses_lone_session_cookie() {
        let m = h("mailrs_session=abc123");
        assert_eq!(extract_token(&m).as_deref(), Some("abc123"));
    }

    #[test]
    fn parses_session_among_others() {
        let m = h("foo=bar; mailrs_session=xyz; baz=qux");
        assert_eq!(extract_token(&m).as_deref(), Some("xyz"));
    }

    #[test]
    fn missing_cookie_returns_none() {
        let m = h("foo=bar");
        assert!(extract_token(&m).is_none());
    }

    #[test]
    fn empty_session_value_yields_empty_string() {
        let m = h("mailrs_session=");
        assert_eq!(extract_token(&m).as_deref(), Some(""));
    }

    #[test]
    fn bearer_agent_key_extracted_and_recognized() {
        let mut m = HeaderMap::new();
        m.insert(
            axum::http::header::AUTHORIZATION,
            HeaderValue::from_static("Bearer mk_abcdef0123456789"),
        );
        let token = extract_token(&m).unwrap();
        assert!(token.starts_with(AGENT_KEY_PREFIX));
    }
}
