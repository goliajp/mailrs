//! Where a request's credential is read from.

use axum::extract::Request;
use axum::http::HeaderMap;

use super::AGENT_KEY_PREFIX;

const SESSION_COOKIE: &str = "mailrs_session";

/// Where a request's credential came from. Only the cookie needs CSRF
/// checks: a page on another site can make a browser send it, but cannot
/// set a header.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum TokenSource {
    Cookie,
    Header,
}

pub(super) fn extract_token(headers: &HeaderMap) -> Option<String> {
    extract_token_with_source(headers).map(|(t, _)| t)
}
/// The token from an `Authorization: Bearer` header or the `mailrs_session`
/// cookie, in that order. Never from the URL: a token there ends up in
/// proxy logs, browser history and `Referer` headers. A request with
/// an `Authorization` header is judged by it alone: a bad one is a 401 and
/// never falls back to the cookie, or junk in the header would buy a
/// cross-site request the cookie's authority without its CSRF check.
/// The session token a request carries, by header or cookie.
pub(crate) fn session_token(headers: &HeaderMap) -> Option<String> {
    extract_token_with_source(headers).map(|(t, _)| t)
}

/// SimpleLogin's clients send the key bare in an `Authentication` header.
/// Taken on SimpleLogin's one path only, and only an agent key, which a
/// cross-site request cannot attach.
pub(super) fn simplelogin_key(req: &Request) -> Option<(String, TokenSource)> {
    if req.uri().path() != crate::handlers::forwarders::SIMPLELOGIN_NEW
        || req
            .headers()
            .contains_key(axum::http::header::AUTHORIZATION)
    {
        return None;
    }
    let v = req.headers().get("authentication")?.to_str().ok()?.trim();
    v.starts_with(AGENT_KEY_PREFIX)
        .then(|| (v.to_string(), TokenSource::Header))
}

pub(super) fn extract_token_with_source(headers: &HeaderMap) -> Option<(String, TokenSource)> {
    if let Some(auth) = headers.get(axum::http::header::AUTHORIZATION) {
        let v = auth.to_str().ok()?.strip_prefix("Bearer ")?.trim();
        return Some((v.to_string(), TokenSource::Header));
    }
    if let Some(cookie_header) = headers.get(axum::http::header::COOKIE)
        && let Ok(raw) = cookie_header.to_str()
    {
        for cookie in raw.split(';') {
            let cookie = cookie.trim();
            if let Some(rest) = cookie.strip_prefix(SESSION_COOKIE)
                && let Some(v) = rest.strip_prefix('=')
            {
                return Some((v.to_string(), TokenSource::Cookie));
            }
        }
    }
    None
}
