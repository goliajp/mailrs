//! Logging in and out: the password check, the pending-link claim,
//! and how a session cookie is issued.

//! `/api/auth/*` REST handlers.

use std::sync::Arc;

use axum::{
    Json,
    extract::State,
    http::{StatusCode, header::SET_COOKIE},
    response::{IntoResponse, Response},
};
use rand_core::Rng;
use serde::{Deserialize, Serialize};

use crate::WebState;
use crate::login_guard::ClientIp;
use mailrs_auth_guard::events::{Channel, Credential, LoginEvent, Outcome};
use mailrs_auth_guard::login::Verdict;

#[derive(Debug, Deserialize)]
pub struct LoginRequest {
    pub address: String,
    pub password: String,
    #[serde(default)]
    pub totp_code: Option<String>,
    #[serde(default)]
    pub admin_code: Option<String>,
}

#[derive(Debug, Serialize)]
pub struct LoginResponse {
    pub address: String,
    pub display_name: String,
    pub permissions: Vec<String>,
    pub is_admin: bool,
    /// Holds `*`: what the monitor and the server pages need.
    pub is_super: bool,
    /// Session token, the same value as the `mailrs_session` cookie. The
    /// apps send it as `Authorization: Bearer`; the web client ignores it
    /// and relies on the HttpOnly cookie.
    pub token: String,
}

/// POST /api/auth/login
///
/// - Resolve the account + argon2 hash via core RPC
/// - Verify password
/// - Generate 32-byte random session token (hex)
/// - Write `session:<token>` to kevy with the SessionInfoWire shape the
///   monolith uses, so either binary can read it
/// - Return 200 with `Set-Cookie: mailrs_session=<token>; HttpOnly; ...`
pub async fn login(
    State(state): State<Arc<WebState>>,
    ClientIp(source): ClientIp,
    headers: axum::http::HeaderMap,
    Json(req): Json<LoginRequest>,
) -> Response {
    // signing a browser in to somebody else's account takes a request from
    // another site; a login form posts from ours
    if let Some(refused) = crate::session::csrf::refuse_foreign_origin(&headers, "/api/auth/login")
    {
        return refused;
    }
    let guard = &*crate::login_guard::GUARD;
    let user_agent = headers
        .get(axum::http::header::USER_AGENT)
        .and_then(|v| v.to_str().ok())
        .map(str::to_string);
    let event = |credential, result| {
        LoginEvent::new(Channel::Web, credential, source, &req.address, result)
            .with_user_agent(user_agent.as_deref())
    };
    let (verdict, account_lock) = guard.password_gate(source, &req.address).await;
    let challenged = account_lock > 0;
    if let Verdict::Locked { .. } = verdict {
        guard
            .record(event(Credential::Password, Outcome::Locked))
            .await;
        return crate::login_guard::locked_response(verdict);
    }
    let acct = match super::password::verify(&state, &req.address, &req.password).await {
        Ok(Some(acct)) => acct,
        Ok(None) => {
            guard.failed(source, &req.address).await;
            guard
                .record(event(Credential::Password, Outcome::BadPassword))
                .await;
            if challenged && req.admin_code.is_none() {
                return super::admin_code::prompt();
            }
            // told why only after a password was tried, and counted as a
            // failure all the same; the page then offers the reset code
            if crate::handlers::auth_recovery::password_cleared_known(&state, &req.address).await {
                return password_cleared_response();
            }
            return StatusCode::UNAUTHORIZED.into_response();
        }
        Err(status) => return status.into_response(),
    };

    if challenged {
        match req.admin_code.as_deref() {
            None => {
                // Delivery errors stay in operator logs. An unauthenticated
                // caller sees the same prompt for correct and wrong passwords.
                if let Err(status) =
                    super::admin_code::issue(&state, &acct.public.address, source).await
                {
                    tracing::error!(%status, "sign-in approval delivery failed");
                }
                guard
                    .record(event(Credential::Password, Outcome::MfaRequired))
                    .await;
                return super::admin_code::prompt();
            }
            Some(code) => match super::admin_code::valid(&acct.public.address, source, code, false)
            {
                Ok(true) => {}
                Ok(false) => {
                    guard.failed(source, &req.address).await;
                    guard
                        .record(event(Credential::Password, Outcome::MfaFailed))
                        .await;
                    return StatusCode::UNAUTHORIZED.into_response();
                }
                Err(status) => return status.into_response(),
            },
        }
    }

    // TOTP gate — if enrolled, require a 6-digit code (or a
    // recovery code) on the login request; otherwise short-circuit
    // with `{ requires_totp: true }` so the UI can prompt.
    //
    // Kevy failure while checking TOTP must NOT fall through to
    // "session issued" — that would let a kevy blink bypass 2FA.
    // Fail closed with 500 instead.
    use crate::handlers::totp_util::{SecondFactor, second_factor};
    match second_factor(&req.address, req.totp_code.as_deref()) {
        Err(status) => {
            tracing::warn!(addr = %req.address, "login: TOTP check failed; rejecting to fail-closed");
            return status.into_response();
        }
        Ok(SecondFactor::NotEnrolled | SecondFactor::Passed) => {}
        Ok(SecondFactor::Missing) => {
            guard
                .record(event(Credential::Password, Outcome::MfaRequired))
                .await;
            return (
                StatusCode::OK,
                Json(serde_json::json!({ "requires_totp": true })),
            )
                .into_response();
        }
        Ok(SecondFactor::Failed) => {
            guard.failed(source, &req.address).await;
            guard
                .record(event(Credential::Totp, Outcome::MfaFailed))
                .await;
            return (
                StatusCode::UNAUTHORIZED,
                Json(serde_json::json!({ "error": "invalid TOTP code" })),
            )
                .into_response();
        }
    }

    // A third-party identity waiting to be linked, if this login was
    // started from one. Claimed here — after the password and any TOTP have
    // been checked, and never before — because the whole point of the
    // prompt is that a password proves the mailbox is yours.
    //
    // The account comes from `acct`, which is what just authenticated. It is
    // never read from the request body: a caller naming somebody else's
    // address must not be able to attach their own Google account to it.
    if challenged {
        match super::admin_code::valid(
            &acct.public.address,
            source,
            req.admin_code.as_deref().unwrap_or_default(),
            true,
        ) {
            Ok(true) => {}
            Ok(false) => return StatusCode::UNAUTHORIZED.into_response(),
            Err(status) => return status.into_response(),
        }
        if guard.approved(&req.address).await.is_err() {
            return StatusCode::SERVICE_UNAVAILABLE.into_response();
        }
    }
    guard.succeeded(source, &req.address).await;
    claim_pending_link(&headers, &acct.public.address).await;
    let origin = crate::handlers::owner_notice::origin_of(&headers, &source.to_string());
    issue_session(
        &state,
        &acct,
        origin,
        Some(event(Credential::Password, Outcome::Ok)),
    )
    .await
}

/// Link the identity parked by an external login, if one is waiting.
///
/// Best-effort by design: failing to link must not fail the login. The user
/// typed a correct password and is entitled to their mail whether or not the
/// convenience of a linked Google account survived the round trip. A failure
/// is logged and the identity simply stays unlinked, which the next attempt
/// can redo.
async fn claim_pending_link(headers: &axum::http::HeaderMap, address: &str) {
    let Some(handle) = cookie_value(headers, "mailrs_pending_link") else {
        return;
    };
    let addr = address.to_string();
    let outcome = tokio::task::spawn_blocking(move || -> std::io::Result<Option<String>> {
        // VarError is not a KevyError, so there is no engine category here
        let url = std::env::var("MAILRS_KEVY_URL").map_err(std::io::Error::other)?;
        let mut c = kevy_client::Connection::connect(&url)?;
        use mailrs_core_sidestate::families::identity_link as link;
        // Single-use: claimed and deleted together, so a captured handle
        // cannot be replayed later against a second account.
        let Some(json) = link::claim_pending(&mut c, &handle)? else {
            return Ok(None);
        };
        let identity: serde_json::Value = serde_json::from_str(&json)?;
        let issuer = identity["issuer"].as_str().unwrap_or_default().to_string();
        let subject = identity["subject"].as_str().unwrap_or_default().to_string();
        if issuer.is_empty() || subject.is_empty() {
            return Ok(None);
        }
        let outcome = link::link(&mut c, &issuer, &subject, &addr)?;
        Ok(Some(format!("{outcome:?} {issuer} {subject}")))
    })
    .await;

    match outcome {
        Ok(Ok(Some(detail))) => {
            tracing::info!(%address, %detail, "external identity linked by password login");
            crate::handlers::audit::record(address, "auth.identity.link", &detail, "");
        }
        Ok(Ok(None)) => {}
        Ok(Err(e)) => tracing::warn!(%address, err = %e, "pending link could not be claimed"),
        Err(e) => tracing::warn!(%address, err = %e, "pending link task failed"),
    }
}

/// One cookie's value out of the header.
pub(crate) fn cookie_value(headers: &axum::http::HeaderMap, name: &str) -> Option<String> {
    let raw = headers.get(axum::http::header::COOKIE)?.to_str().ok()?;
    for cookie in raw.split(';') {
        let cookie = cookie.trim();
        if let Some(rest) = cookie.strip_prefix(name)
            && let Some(v) = rest.strip_prefix('=')
            && !v.is_empty()
        {
            return Some(v.to_string());
        }
    }
    None
}

/// Mint a session for an account that has just proved it owns itself.
///
/// Shared because there is now more than one way to prove it. A second copy
/// of this would be a second definition of what a session is — the token
/// shape, the blob the auth middleware reads, the per-user index that makes
/// "revoke everything" possible, and the cookie flags. Those drifting apart
/// is not a cosmetic problem: the middleware reads one shape, and a login
/// that writes a different one produces a session that authenticates nobody.
pub(crate) async fn issue_session(
    state: &Arc<WebState>,
    acct: &mailrs_core_api::method::admin::AccountWithHashWire,
    origin: crate::handlers::owner_notice::Origin,
    signed_in: Option<LoginEvent>,
) -> axum::response::Response {
    // Permissions for the login response — fastcore-only.
    let perms = state
        .core
        .effective_permissions(&acct.public.address)
        .await
        .ok();

    // Generate token + write to kevy in the same shape as the monolith.
    let mut bytes = [0u8; 32];
    rand_core::UnwrapErr(getrandom::SysRng).fill_bytes(&mut bytes);
    let token: String = bytes.iter().map(|b| format!("{b:02x}")).collect();
    if let Some(e) = signed_in {
        crate::login_guard::GUARD
            .record(e.with_session(&super::sessions::list_id_of_token(&token)))
            .await;
    }

    let empty_strings: Vec<String> = Vec::new();
    let perms_obj = match perms.as_ref() {
        Some(p) => serde_json::json!({
            "permissions": p.permissions,
            "is_super": p.is_super,
            "accessible_domains": empty_strings.clone(),
            "send_as": p.send_as,
        }),
        None => serde_json::json!({
            "permissions": empty_strings.clone(),
            "is_super": false,
            "accessible_domains": empty_strings.clone(),
            "send_as": empty_strings.clone(),
        }),
    };
    let now = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_secs())
        .unwrap_or(0);
    // where it was signed in from, for the owner's list of sessions
    let blob = serde_json::json!({
        "address": acct.public.address,
        "display_name": acct.public.display_name,
        "permissions": perms_obj,
        "created_at_unix": now,
        "last_seen_unix": now,
        "ip": origin.ip,
        "user_agent": origin.user_agent,
    });
    let blob_bytes = match serde_json::to_vec(&blob) {
        Ok(b) => b,
        Err(_) => return StatusCode::INTERNAL_SERVER_ERROR.into_response(),
    };

    let kevy_url = std::env::var("MAILRS_KEVY_URL").ok();
    if let Some(url) = kevy_url {
        let token_clone = token.clone();
        let addr_clone = acct.public.address.clone();
        let ua = origin.user_agent.clone();
        let device = tokio::task::spawn_blocking(
            move || -> std::io::Result<mailrs_core_sidestate::families::devices::Device> {
                let mut c = kevy_client::Connection::connect(&url)?;
                let key = mailrs_core_sidestate::keys::session::session_key(&token_clone);
                c.set_with_ttl(
                    key.as_bytes(),
                    &blob_bytes,
                    std::time::Duration::from_secs(7 * 24 * 3600),
                )?;
                super::revoke::index_session(&mut c, &addr_clone, &token_clone)?;
                mailrs_core_sidestate::families::devices::sign_in(
                    &mut c,
                    &addr_clone,
                    &ua,
                    now as i64,
                )
            },
        )
        .await;
        match device {
            Ok(Ok(mailrs_core_sidestate::families::devices::Device::New)) => {
                crate::handlers::owner_notice::notify_owner(
                    Some(state),
                    &acct.public.address,
                    crate::security_mail::Notice::NewSignIn,
                    origin,
                    &[],
                )
                .await;
            }
            Ok(Ok(_)) => {}
            Ok(Err(e)) => tracing::warn!(error = %e, "login: session or device not recorded"),
            Err(e) => tracing::warn!(error = %e, "login: recording the session failed"),
        }
    } else {
        tracing::warn!("login: MAILRS_KEVY_URL unset — token NOT persisted");
    }

    let display = acct.public.display_name.clone();
    let address = acct.public.address.clone();
    crate::handlers::audit::record(&address, "auth.login", &address, "");
    let is_admin = perms
        .as_ref()
        .is_some_and(crate::handlers::kevy_util::is_admin);
    let is_super = perms.as_ref().is_some_and(|p| p.is_super);
    let perms_vec = perms.map(|p| p.permissions).unwrap_or_default();
    let body = Json(LoginResponse {
        is_admin,
        is_super,
        address,
        display_name: display,
        permissions: perms_vec,
        token: token.clone(),
    });
    let cookie =
        format!("mailrs_session={token}; Path=/; HttpOnly; Secure; SameSite=Lax; Max-Age=604800");

    let mut resp = body.into_response();
    if let Ok(v) = axum::http::HeaderValue::from_str(&cookie) {
        resp.headers_mut().insert(SET_COOKIE, v);
    }
    resp.headers_mut()
        .append(SET_COOKIE, crate::session::csrf::set_cookie(&token));
    resp
}

/// POST /api/auth/logout
///
/// Deletes the session's blob in kevy. The cookie is also cleared
/// via `Set-Cookie: mailrs_session=; Max-Age=0`.
pub async fn logout(req: axum::extract::Request) -> Response {
    // the cookie for the browser, the bearer header for the apps and for
    // scripts; an agent key is not a session and is revoked on its own page
    let token = cookie_value(req.headers(), "mailrs_session").or_else(|| {
        req.headers()
            .get(axum::http::header::AUTHORIZATION)
            .and_then(|h| h.to_str().ok())
            .and_then(|raw| raw.strip_prefix("Bearer "))
            .map(|t| t.trim().to_string())
            .filter(|t| !t.is_empty() && !t.starts_with(crate::session::AGENT_KEY_PREFIX))
    });

    if let Some(t) = token {
        let ended = crate::handlers::kevy_util::with_kevy(move |c| end_session(c, &t));
        if ended.is_err() {
            return StatusCode::SERVICE_UNAVAILABLE.into_response();
        }
    }

    let cookie = "mailrs_session=; Path=/; HttpOnly; Secure; SameSite=Lax; Max-Age=0";
    let mut resp = StatusCode::NO_CONTENT.into_response();
    if let Ok(v) = axum::http::HeaderValue::from_str(cookie) {
        resp.headers_mut().insert(SET_COOKIE, v);
    }
    resp.headers_mut()
        .append(SET_COOKIE, crate::session::csrf::clear_cookie());
    resp
}

/// Delete one session and its entry in the owner's index, wherever it is
/// stored: under the token's hash, or under the token for one issued
/// before hashing that has not been used since.
pub(crate) fn end_session(c: &mut kevy_client::Connection, token: &str) -> std::io::Result<()> {
    use mailrs_core_sidestate::keys::session::{
        by_addr_key, confirm_failures_key, confirmed_key, legacy_session_key, session_key,
        session_ref,
    };
    let stored = session_key(token);
    let legacy = legacy_session_key(token);
    let (mark, failures) = (
        confirmed_key(&session_ref(token)),
        confirm_failures_key(&session_ref(token)),
    );
    let mut owner = None;
    for key in [&stored, &legacy] {
        if owner.is_none() {
            owner = c
                .get(key.as_bytes())?
                .and_then(|raw| serde_json::from_slice::<serde_json::Value>(&raw).ok())
                .and_then(|v| v.get("address").and_then(|a| a.as_str()).map(String::from));
        }
    }
    c.del(&[
        stored.as_bytes(),
        legacy.as_bytes(),
        mark.as_bytes(),
        failures.as_bytes(),
    ])?;
    if let Some(owner) = owner {
        c.srem(
            by_addr_key(&owner).as_bytes(),
            &[session_ref(token).as_bytes(), token.as_bytes()],
        )?;
        // the server's half of signing out, whatever the app did first
        mailrs_core_sidestate::families::push_devices::drop_for_session(
            c,
            &owner,
            &session_ref(token),
        )?;
    }
    Ok(())
}

/// `401 password_cleared` with whom to ask for a reset code, from
/// `MAILRS_RESET_CONTACT_NAME` and `MAILRS_RESET_CONTACT`.
fn password_cleared_response() -> Response {
    let read = |name| std::env::var(name).unwrap_or_default();
    (
        StatusCode::UNAUTHORIZED,
        Json(serde_json::json!({
            "error": "password_cleared",
            "contact": {
                "name": read("MAILRS_RESET_CONTACT_NAME"),
                "address": read("MAILRS_RESET_CONTACT"),
            },
        })),
    )
        .into_response()
}

#[cfg(test)]
mod tests {
    use mailrs_core_sidestate::families::push_devices::{self, Asker, Registration};
    use mailrs_core_sidestate::keys::push::tokens_key;
    use mailrs_core_sidestate::keys::session::{index_session, session_key, session_ref};

    #[test]
    fn signing_out_stops_pushes_to_the_devices_that_session_registered() {
        let mut c = kevy_client::Connection::connect("mem://logout-push").unwrap();
        let (phone, laptop) = ("a".repeat(64), "b".repeat(64));
        for (t, token) in [(&phone, "t-phone"), (&laptop, "t-laptop")] {
            c.set(session_key(t).as_bytes(), br#"{"address":"a@x.test"}"#)
                .unwrap();
            index_session(&mut c, "a@x.test", t).unwrap();
            let by = Asker {
                session: Some(&session_ref(t)),
                resume: false,
            };
            let reg = Registration::Apns {
                token,
                platform: "ios",
            };
            push_devices::register(&mut c, "a@x.test", reg, by, 1).unwrap();
        }
        super::end_session(&mut c, &phone).unwrap();
        let left = c.hkeys(tokens_key("a@x.test").as_bytes()).unwrap();
        assert_eq!(left, vec![b"t-laptop".to_vec()]);
    }
}
