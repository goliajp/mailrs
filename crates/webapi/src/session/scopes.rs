//! Agent-key scope vocabulary and the REST enforcement rule.
//!
//! Vocabulary: `admin` (everything), `mail:write` (read + write, no
//! /api/admin), `mail:read` (GET/HEAD only, no /api/admin), `mail:send`
//! (send, and list the sends this key made; nothing else), `masked_email`
//! (the account's masked addresses over REST and JMAP `MaskedEmail/*`;
//! no mail, no send, no settings), `jmap` (JMAP only, all of it: mail
//! read and write, sending, uploads, push; for mail clients and
//! scripts), `mock` (only
//! /api/mock/…), `mock:{ns}` (only that one mock namespace, cannot create
//! or delete it). A key with no scope is refused everywhere; full owner
//! access is the `admin` scope, named. A key with several scopes gets the
//! union of what each one allows. No key, of any scope, can create or
//! revoke keys: that takes a signed-in session.

use axum::http::{Method, StatusCode};

const MOCK_PREFIX: &str = "/api/mock";
const MOCK_NAMESPACES: &str = "/api/mock/namespaces";

/// Scopes of the caller, inserted by the session middleware next to
/// `AuthedUser` on every authenticated request. Empty for a browser session
/// only. The authentication layer rejects an unscoped agent key.
#[derive(Debug, Clone, Default)]
pub struct AgentScopes(pub Vec<String>);

impl AgentScopes {
    /// See [`mock_ns_restriction`].
    pub fn mock_ns_restriction(&self) -> Option<Vec<String>> {
        mock_ns_restriction(&self.0)
    }
}

/// True when the key may only send: the sends listing is narrowed to its
/// own, and MCP refuses it.
pub fn send_only(scopes: &[String]) -> bool {
    !scopes.is_empty() && scopes.iter().all(|s| s == "mail:send")
}

/// True when the key may only manage masked addresses: JMAP answers it
/// `MaskedEmail/*` and nothing else.
pub fn masked_only(scopes: &[String]) -> bool {
    !scopes.is_empty() && scopes.iter().all(|s| s == "masked_email")
}

/// True when `scope` is in the vocabulary `create_agent_key` accepts.
pub fn is_known_scope(scope: &str) -> bool {
    match scope {
        "admin" | "mail:read" | "mail:write" | "mail:send" | "masked_email" | "jmap" | "mock" => {
            true
        }
        _ => scope
            .strip_prefix("mock:")
            .is_some_and(|ns| mailrs_mock::validate_namespace(ns).is_ok()),
    }
}

/// 400 unless there is at least one scope and every scope is in the
/// vocabulary: a new key names what it may do.
pub fn validate_agent_scopes(scopes: &[String]) -> Result<(), StatusCode> {
    match !scopes.is_empty() && scopes.iter().all(|s| is_known_scope(s)) {
        true => Ok(()),
        false => Err(StatusCode::BAD_REQUEST),
    }
}

/// Which mock namespaces the caller may touch. `None` = every namespace the
/// owner can reach (empty scopes, or any of `admin` / `mock` / `mail:*`);
/// `Some(list)` = only the namespaces named by its `mock:{ns}` scopes.
/// Holders of `Some(_)` can neither create nor delete namespaces, and a
/// namespace listing must be filtered down to `list`.
pub fn mock_ns_restriction(scopes: &[String]) -> Option<Vec<String>> {
    let unrestricted = scopes.is_empty()
        || scopes
            .iter()
            .any(|s| matches!(s.as_str(), "admin" | "mock" | "mail:read" | "mail:write"));
    if unrestricted {
        return None;
    }
    Some(
        scopes
            .iter()
            .filter_map(|s| s.strip_prefix("mock:"))
            .map(str::to_string)
            .collect(),
    )
}

/// The masked-address routes a `masked_email` key reaches, beside JMAP.
const MASKED_EMAILS: &str = "/api/masked-emails";

/// Where keys are made and revoked.
const AGENT_KEYS: &str = "/api/agent/keys";

/// All a `mail:send` key reaches. The sends listing answers it with the
/// sends this key made, not its owner's.
const SEND_ONLY: [(Method, &str); 3] = [
    (Method::POST, "/api/mail/send"),
    (Method::POST, "/api/mail/send-multipart"),
    (Method::GET, "/api/mail/sends"),
];

/// A mailbox key may identify its owner. Only a personal session can inspect
/// or change that person's login methods, sessions and account recovery.
pub(super) fn requires_personal_session(path: &str) -> bool {
    (under(path, "/api/auth") && path != "/api/auth/me")
        || under(path, AGENT_KEYS)
        || under(path, "/api/agent/webhooks")
        || under(path, "/api/reset-codes")
}

pub(super) fn agent_scopes_allow(scopes: &[String], method: &Method, path: &str) -> bool {
    if requires_personal_session(path) {
        return false;
    }
    scopes.iter().any(|s| scope_allows(s, method, path))
}

fn scope_allows(scope: &str, method: &Method, path: &str) -> bool {
    let admin_path = path.starts_with("/api/admin");
    match scope {
        "admin" => true,
        "mail:write" => !admin_path,
        "mail:read" => !admin_path && matches!(*method, Method::GET | Method::HEAD),
        "mail:send" => SEND_ONLY.iter().any(|(m, p)| m == method && *p == path),
        "masked_email" => {
            under(path, MASKED_EMAILS)
                || (*method == Method::GET && matches!(path, "/.well-known/jmap" | "/jmap/session"))
                || (*method == Method::POST
                    && matches!(
                        path,
                        "/jmap" | "/jmap/api/" | "/api/alias/random/new" | "/api/v1/aliases"
                    ))
        }
        "jmap" => path == "/.well-known/jmap" || under(path, "/jmap"),
        "mock" => under(path, MOCK_PREFIX),
        _ => match scope.strip_prefix("mock:") {
            Some(ns) if mailrs_mock::validate_namespace(ns).is_ok() => {
                mock_ns_allows(ns, method, path)
            }
            _ => false,
        },
    }
}

fn mock_ns_allows(ns: &str, method: &Method, path: &str) -> bool {
    if path == MOCK_NAMESPACES {
        // the listing handler filters by `mock_ns_restriction`
        return *method == Method::GET;
    }
    let base = format!("{MOCK_NAMESPACES}/{ns}");
    match path.strip_prefix(base.as_str()) {
        Some("") => *method != Method::DELETE,
        Some(rest) => rest.starts_with('/'),
        None => false,
    }
}

fn under(path: &str, prefix: &str) -> bool {
    path.strip_prefix(prefix)
        .is_some_and(|rest| rest.is_empty() || rest.starts_with('/'))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn s(v: &[&str]) -> Vec<String> {
        v.iter().map(|x| x.to_string()).collect()
    }

    /// A `jmap` key reaches every JMAP route and nothing else.
    #[test]
    fn a_jmap_key_reaches_jmap_only() {
        let k = s(&["jmap"]);
        assert!(validate_agent_scopes(&k).is_ok());
        for (m, p) in [
            (Method::GET, "/.well-known/jmap"),
            (Method::POST, "/jmap"),
            (Method::POST, "/jmap/api/"),
            (Method::POST, "/jmap/upload/a@b.jp/"),
            (Method::GET, "/jmap/download/a@b.jp/B1/x.eml"),
            (Method::GET, "/jmap/eventsource/"),
        ] {
            assert!(agent_scopes_allow(&k, &m, p), "{m} {p}");
        }
        for (m, p) in [
            (Method::GET, "/api/conversations"),
            (Method::POST, "/api/mail/send"),
            (Method::GET, "/jmapx"),
            (Method::POST, "/api/agent/keys"),
        ] {
            assert!(!agent_scopes_allow(&k, &m, p), "{m} {p}");
        }
    }

    #[test]
    fn a_key_with_no_scope_reaches_nothing() {
        assert!(!agent_scopes_allow(
            &[],
            &Method::POST,
            "/api/admin/domains"
        ));
        assert!(!agent_scopes_allow(&[], &Method::GET, "/api/conversations"));
    }

    /// A masked-address key manages masks over REST and JMAP, and reaches
    /// no mail, no send and no settings.
    #[test]
    fn a_masked_email_key_reaches_masks_only() {
        let k = s(&["masked_email"]);
        assert!(masked_only(&k));
        assert!(!masked_only(&s(&["masked_email", "mail:read"])));
        assert!(validate_agent_scopes(&k).is_ok());
        for (m, p) in [
            (Method::GET, "/api/masked-emails"),
            (Method::POST, "/api/masked-emails"),
            (Method::PATCH, "/api/masked-emails/a.b.000001@x.jp"),
            (Method::GET, "/.well-known/jmap"),
            (Method::POST, "/jmap"),
            (Method::GET, "/jmap/session"),
            (Method::POST, "/jmap/api/"),
            (Method::POST, "/api/alias/random/new"),
            (Method::POST, "/api/v1/aliases"),
        ] {
            assert!(agent_scopes_allow(&k, &m, p), "{m} {p}");
        }
        for (m, p) in [
            (Method::GET, "/api/conversations"),
            (Method::POST, "/api/mail/send"),
            (Method::GET, "/api/settings/prefs"),
            (Method::POST, "/api/agent/keys"),
            (Method::GET, "/jmap/eventsource/"),
        ] {
            assert!(!agent_scopes_allow(&k, &m, p), "{m} {p}");
        }
    }

    #[test]
    fn no_key_manages_keys() {
        for scopes in [s(&[]), s(&["admin"]), s(&["mail:write"]), s(&["mail:read"])] {
            assert!(!agent_scopes_allow(
                &scopes,
                &Method::POST,
                "/api/agent/keys"
            ));
            assert!(!agent_scopes_allow(
                &scopes,
                &Method::GET,
                "/api/agent/keys"
            ));
            assert!(!agent_scopes_allow(
                &scopes,
                &Method::DELETE,
                "/api/agent/keys/3"
            ));
        }
        assert!(agent_scopes_allow(
            &s(&["mail:write"]),
            &Method::GET,
            "/api/agent/keysmith"
        ));
    }

    #[test]
    fn admin_scope_grants_everything() {
        let scopes = s(&["admin"]);
        assert!(agent_scopes_allow(
            &scopes,
            &Method::DELETE,
            "/api/admin/aliases/x"
        ));
    }

    #[test]
    fn mail_read_is_get_only_and_never_admin() {
        let scopes = s(&["mail:read"]);
        assert!(agent_scopes_allow(
            &scopes,
            &Method::GET,
            "/api/conversations"
        ));
        assert!(!agent_scopes_allow(
            &scopes,
            &Method::POST,
            "/api/mail/send"
        ));
        assert!(!agent_scopes_allow(
            &scopes,
            &Method::GET,
            "/api/admin/accounts"
        ));
    }

    #[test]
    fn mail_write_allows_writes_but_not_admin() {
        let scopes = s(&["mail:write"]);
        assert!(agent_scopes_allow(&scopes, &Method::POST, "/api/mail/send"));
        assert!(agent_scopes_allow(
            &scopes,
            &Method::GET,
            "/api/conversations"
        ));
        assert!(!agent_scopes_allow(
            &scopes,
            &Method::GET,
            "/api/admin/accounts"
        ));
    }

    #[test]
    fn unknown_scope_denies_everything() {
        // a key created with scopes: ["read"] (not in the vocabulary)
        // must not silently gain access
        let scopes = s(&["read"]);
        assert!(!agent_scopes_allow(
            &scopes,
            &Method::POST,
            "/api/mail/send"
        ));
        assert!(!agent_scopes_allow(
            &scopes,
            &Method::GET,
            "/api/conversations"
        ));
    }

    #[test]
    fn mail_scopes_cover_mock_paths() {
        let read = s(&["mail:read"]);
        assert!(agent_scopes_allow(
            &read,
            &Method::GET,
            "/api/mock/namespaces/acme"
        ));
        assert!(!agent_scopes_allow(
            &read,
            &Method::POST,
            "/api/mock/namespaces"
        ));
        let write = s(&["mail:write"]);
        assert!(agent_scopes_allow(
            &write,
            &Method::POST,
            "/api/mock/namespaces"
        ));
    }

    #[test]
    fn mock_scope_is_limited_to_mock_paths() {
        let scopes = s(&["mock"]);
        assert!(agent_scopes_allow(
            &scopes,
            &Method::POST,
            "/api/mock/namespaces"
        ));
        assert!(agent_scopes_allow(
            &scopes,
            &Method::DELETE,
            "/api/mock/namespaces/acme"
        ));
        assert!(agent_scopes_allow(&scopes, &Method::GET, "/api/mock"));
        assert!(!agent_scopes_allow(&scopes, &Method::GET, "/api/mockery"));
        assert!(!agent_scopes_allow(
            &scopes,
            &Method::GET,
            "/api/conversations"
        ));
        assert!(!agent_scopes_allow(
            &scopes,
            &Method::POST,
            "/api/mail/send"
        ));
        assert!(!agent_scopes_allow(
            &scopes,
            &Method::GET,
            "/api/admin/accounts"
        ));
    }

    #[test]
    fn mock_ns_scope_is_limited_to_its_namespace() {
        let scopes = s(&["mock:acme"]);
        let m = |method: Method, path: &str| agent_scopes_allow(&scopes, &method, path);
        assert!(m(Method::GET, "/api/mock/namespaces"));
        assert!(!m(Method::POST, "/api/mock/namespaces"));
        assert!(m(Method::GET, "/api/mock/namespaces/acme"));
        assert!(m(Method::PATCH, "/api/mock/namespaces/acme"));
        assert!(!m(Method::DELETE, "/api/mock/namespaces/acme"));
        assert!(m(Method::GET, "/api/mock/namespaces/acme/messages"));
        assert!(m(Method::DELETE, "/api/mock/namespaces/acme/messages/7"));
        assert!(!m(Method::GET, "/api/mock/namespaces/acme2"));
        assert!(!m(Method::GET, "/api/mock/namespaces/other/messages"));
        assert!(!m(Method::GET, "/api/mock/other"));
        assert!(!m(Method::GET, "/api/conversations"));
    }

    #[test]
    fn invalid_mock_ns_scope_grants_nothing() {
        let scopes = s(&["mock:"]);
        assert!(!agent_scopes_allow(
            &scopes,
            &Method::GET,
            "/api/mock/namespaces/"
        ));
        assert!(!agent_scopes_allow(
            &scopes,
            &Method::GET,
            "/api/mock/namespaces"
        ));
    }

    #[test]
    fn vocabulary() {
        for ok in ["admin", "mail:read", "mail:write", "mock", "mock:acme"] {
            assert!(is_known_scope(ok), "{ok}");
        }
        for bad in ["read", "mock:", "mock:A", "mock:-x", "mail:*", ""] {
            assert!(!is_known_scope(bad), "{bad}");
        }
        assert_eq!(validate_agent_scopes(&s(&["mock", "mock:acme"])), Ok(()));
        assert_eq!(
            validate_agent_scopes(&s(&["mock", "bogus"])),
            Err(StatusCode::BAD_REQUEST)
        );
        assert_eq!(validate_agent_scopes(&[]), Err(StatusCode::BAD_REQUEST));
    }

    #[test]
    fn mock_ns_restriction_rules() {
        assert_eq!(mock_ns_restriction(&[]), None);
        assert_eq!(mock_ns_restriction(&s(&["mock"])), None);
        assert_eq!(mock_ns_restriction(&s(&["admin"])), None);
        assert_eq!(mock_ns_restriction(&s(&["mock:a", "mail:read"])), None);
        assert_eq!(
            mock_ns_restriction(&s(&["mock:a", "mock:b"])),
            Some(s(&["a", "b"]))
        );
    }

    #[test]
    fn mail_send_reaches_sending_and_its_own_sends_only() {
        let send = s(&["mail:send"]);
        assert!(agent_scopes_allow(&send, &Method::POST, "/api/mail/send"));
        assert!(agent_scopes_allow(
            &send,
            &Method::POST,
            "/api/mail/send-multipart"
        ));
        assert!(agent_scopes_allow(&send, &Method::GET, "/api/mail/sends"));
        for (method, path) in [
            (Method::GET, "/api/conversations"),
            (Method::GET, "/api/conversations/t1"),
            (Method::GET, "/api/conversations/search"),
            (Method::GET, "/api/messages/m1"),
            (Method::GET, "/api/mail/sends/m1/source"),
            (Method::POST, "/api/mail/sends/m1/resend"),
            (Method::DELETE, "/api/mail/sends/m1"),
            (Method::GET, "/api/mail/export"),
            (Method::GET, "/api/contacts"),
            (Method::GET, "/api/settings"),
            (Method::PUT, "/api/settings"),
            (Method::GET, "/api/drafts"),
            (Method::GET, "/api/admin/audit"),
            (Method::GET, "/api/admin/accounts"),
            (Method::GET, "/api/agent/keys"),
            (Method::POST, "/api/agent/keys"),
            (Method::GET, "/api/mock/namespaces"),
            (Method::GET, "/api/auth/me"),
            (Method::POST, "/api/mail/send/"),
            (Method::GET, "/api/mail/send"),
        ] {
            assert!(!agent_scopes_allow(&send, &method, path), "{method} {path}");
        }
        assert_eq!(mock_ns_restriction(&send), Some(Vec::new()));
    }

    #[test]
    fn only_a_key_with_nothing_but_mail_send_is_send_only() {
        assert!(send_only(&s(&["mail:send"])));
        assert!(!send_only(&s(&["mail:send", "mail:read"])));
        assert!(!send_only(&s(&["mail:write"])));
        assert!(!send_only(&[]));
        assert!(validate_agent_scopes(&s(&["mail:send"])).is_ok());
    }
}
