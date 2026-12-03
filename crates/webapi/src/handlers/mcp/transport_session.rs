//! rmcp's server object holds the identity from initialization. Bind its opaque
//! transport ID to the credential resolved on each HTTP request, including
//! stream reconnects and DELETE. The session manager and its key live together
//! in this process, so restarting it expires the external handles as well.
use std::sync::LazyLock;

use axum::http::{HeaderMap, HeaderValue, StatusCode};
use hmac::{Hmac, KeyInit, Mac};
use sha2::Sha256;

use crate::session::AgentAuth;

const HEADER: &str = "mcp-session-id";
static KEY: LazyLock<Option<[u8; 32]>> = LazyLock::new(|| {
    let mut bytes = [0; 32];
    getrandom::fill(&mut bytes).ok().map(|()| bytes)
});

pub(super) struct Binding(Hmac<Sha256>);

impl Binding {
    pub(super) fn current(
        auth: Option<&AgentAuth>,
        headers: &HeaderMap,
    ) -> Result<Self, StatusCode> {
        let key = KEY.as_ref().ok_or(StatusCode::SERVICE_UNAVAILABLE)?;
        let mut mac =
            <Hmac<Sha256> as KeyInit>::new_from_slice(key).expect("HMAC accepts a 32-byte key");
        if auth.is_some() {
            // resolve_auth_from_headers accepts only this bearer source.
            let token = headers
                .get(axum::http::header::AUTHORIZATION)
                .and_then(|v| v.as_bytes().strip_prefix(b"Bearer "))
                .ok_or(StatusCode::UNAUTHORIZED)?
                .trim_ascii();
            mac.update(&(token.len() as u64).to_be_bytes());
            mac.update(token);
        }
        let identity = auth.map(|a| {
            let mut scopes: Vec<_> = a.scopes.iter().map(String::as_str).collect();
            scopes.sort_unstable();
            scopes.dedup();
            (&a.user, a.key_id, a.session.as_ref().map(|s| &s.0), scopes)
        });
        let encoded =
            serde_json::to_vec(&identity).map_err(|_| StatusCode::INTERNAL_SERVER_ERROR)?;
        mac.update(&encoded);
        mac.update(b"\0");
        Ok(Self(mac))
    }

    fn tag(&self, raw: &str) -> Hmac<Sha256> {
        let mut mac = self.0.clone();
        mac.update(raw.as_bytes());
        mac
    }

    pub(super) fn open(&self, headers: &mut HeaderMap) -> Result<(), StatusCode> {
        let Some(external) = headers.get(HEADER) else {
            return Ok(());
        };
        let (raw, suffix) = external
            .to_str()
            .ok()
            .and_then(|s| s.rsplit_once('.'))
            .ok_or(StatusCode::NOT_FOUND)?;
        let mut tag = [0; 32];
        hex::decode_to_slice(suffix, &mut tag).map_err(|_| StatusCode::NOT_FOUND)?;
        self.tag(raw)
            .verify_slice(&tag)
            .map_err(|_| StatusCode::NOT_FOUND)?;
        let raw = HeaderValue::from_str(raw).map_err(|_| StatusCode::NOT_FOUND)?;
        headers.insert(HEADER, raw);
        Ok(())
    }

    pub(super) fn seal(&self, headers: &mut HeaderMap) -> Result<(), StatusCode> {
        let Some(raw) = headers.get(HEADER) else {
            return Ok(());
        };
        let raw = raw
            .to_str()
            .map_err(|_| StatusCode::INTERNAL_SERVER_ERROR)?;
        let tag = hex::encode(self.tag(raw).finalize().into_bytes());
        let handle = HeaderValue::from_str(&format!("{raw}.{tag}"))
            .map_err(|_| StatusCode::INTERNAL_SERVER_ERROR)?;
        headers.insert(HEADER, handle);
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use axum::http::header::AUTHORIZATION;

    #[test]
    fn the_resolved_credential_and_current_grants_bind_the_session_handle() {
        let mut auth = AgentAuth {
            identity: None,
            user: "operator@example.test".into(),
            key_id: Some(7),
            scopes: vec!["mail:read".into(), "mail:write".into()],
            session: None,
        };
        let mut request = HeaderMap::new();
        request.insert(AUTHORIZATION, HeaderValue::from_static("Bearer fixture-a"));
        let mut response = HeaderMap::new();
        response.insert(HEADER, HeaderValue::from_static("transport-session"));
        Binding::current(Some(&auth), &request)
            .unwrap()
            .seal(&mut response)
            .unwrap();

        auth.scopes.reverse();
        let mut reopened = response.clone();
        Binding::current(Some(&auth), &request)
            .unwrap()
            .open(&mut reopened)
            .unwrap();
        assert_eq!(reopened[HEADER], "transport-session");
        auth.scopes.pop();
        assert_eq!(
            Binding::current(Some(&auth), &request)
                .unwrap()
                .open(&mut response.clone()),
            Err(StatusCode::NOT_FOUND)
        );
        auth.scopes.push("mail:read".into());
        request.insert(AUTHORIZATION, HeaderValue::from_static("Bearer fixture-b"));
        assert_eq!(
            Binding::current(Some(&auth), &request)
                .unwrap()
                .open(&mut response.clone()),
            Err(StatusCode::NOT_FOUND)
        );
        assert_eq!(
            Binding::current(None, &HeaderMap::new())
                .unwrap()
                .open(&mut response),
            Err(StatusCode::NOT_FOUND)
        );
    }
}
