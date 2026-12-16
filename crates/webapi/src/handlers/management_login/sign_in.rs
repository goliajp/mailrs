//! The two steps of a passkey sign-in: a challenge, then its assertion.

use std::{io, time::Duration};

use axum::{
    Json,
    http::{HeaderMap, HeaderValue, StatusCode, header},
    response::{IntoResponse, Response},
};
use mailrs_core_sidestate::installation::login;
use serde::{Deserialize, Serialize};
use serde_json::{Map, Value};
use sha2::{Digest, Sha256};
use webauthn_l3::PendingAuthentication;

use super::passkeys::KeySet;
use super::{
    FLOW, SESSION, SESSION_SECONDS, Session, authenticator, cookie, denied, generation,
    read_cookie, reference, store, take, token,
};
use crate::handlers::management_enrollment::{browser_options, relying_party};
use crate::login_guard::ClientIp;

#[derive(Serialize, Deserialize)]
struct Pending {
    username: String,
    admin_id: String,
    installation_id: String,
    #[serde(default)]
    installation_epoch: Option<String>,
    snapshot: Vec<u8>,
    // the `webauthn_l3` JSON form of the pending login
    assertion: String,
}

#[derive(Deserialize)]
pub(crate) struct Start {
    username: String,
}

pub(crate) async fn start(
    ip: ClientIp,
    headers: HeaderMap,
    Json(req): Json<Start>,
) -> Result<Response, StatusCode> {
    let rp = relying_party(&headers)?;
    if req.username.len() > 64 {
        return Err(StatusCode::BAD_REQUEST);
    }
    let (options, flow) = store(move |db| {
        let bucket = chrono::Utc::now().timestamp() / 60;
        let source = mailrs_auth_guard::normalize_ip(ip.0);
        let limit = format!("management:v3:login-start:{bucket}:{source}");
        let mut txn = db.multi()?;
        txn.incr(limit.as_bytes())?;
        txn.queue(&[b"EXPIRE", limit.as_bytes(), b"120"])?;
        let mut replies = txn.exec_typed()?;
        let count = replies.next_int()?;
        if replies.next_int()? != 1 {
            return Err(io::Error::other("login limit unavailable"));
        }
        if count > 60 {
            return Err(io::Error::new(
                io::ErrorKind::WouldBlock,
                "too many login requests",
            ));
        }
        // Unknown and unenrolled names also receive a challenge when the owner
        // is enrolled. Finish always resolves the requested name again.
        let (admin, raw) = match login::registered(db, &req.username) {
            Err(error)
                if matches!(
                    error.kind(),
                    io::ErrorKind::NotFound
                        | io::ErrorKind::PermissionDenied
                        | io::ErrorKind::InvalidInput
                ) =>
            {
                let owner = mailrs_core_sidestate::installation::administrators::current_owner(db)?;
                login::registered(db, &owner.username)?
            }
            result => result?,
        };
        let keys = KeySet::read(&raw)?
            .keys
            .into_iter()
            .map(|k| k.credential)
            .collect::<Vec<_>>();
        let (options, assertion) = rp.start_authentication(&keys).map_err(|_| denied())?;
        let flow = token()?;
        let pending = Pending {
            username: req.username,
            installation_epoch: login::session_epoch(db, &admin.installation_id)?,
            installation_id: admin.installation_id,
            admin_id: admin.id,
            snapshot: Sha256::digest(raw).to_vec(),
            assertion: assertion.to_json(),
        };
        db.set_with_ttl(
            reference("login-flow", &flow).as_bytes(),
            &serde_json::to_vec(&pending)?,
            Duration::from_secs(120),
        )?;
        Ok((browser_options(&options)?, flow))
    })
    .await?;
    Ok((
        [
            (header::SET_COOKIE, cookie(FLOW, &flow, 120)),
            (header::CACHE_CONTROL, HeaderValue::from_static("no-store")),
        ],
        Json(options),
    )
        .into_response())
}

#[derive(Deserialize)]
pub(crate) struct Assertion {
    // the browser's AuthenticationResponseJSON
    #[serde(flatten)]
    credential: Map<String, Value>,
    verification_code: Option<String>,
}

pub(crate) async fn finish(
    headers: HeaderMap,
    Json(assertion): Json<Assertion>,
) -> Result<Response, StatusCode> {
    let rp = relying_party(&headers)?;
    let flow = read_cookie(&headers, FLOW)?;
    let credential =
        serde_json::to_vec(&assertion.credential).map_err(|_| StatusCode::BAD_REQUEST)?;
    let session = store(move |db| {
        let flow_key = reference("login-flow", &flow);
        // taken before verifying: a flow is used at most once
        let data = take(db, &flow_key)?.ok_or_else(denied)?;
        let pending: Pending = serde_json::from_slice(&data)?;
        let state =
            PendingAuthentication::from_json(pending.assertion.as_bytes()).map_err(|_| denied())?;
        let (admin, raw) = login::registered(db, &pending.username)?;
        if !admin.username.eq_ignore_ascii_case(&pending.username)
            || admin.id != pending.admin_id
            || admin.installation_id != pending.installation_id
            || login::session_epoch(db, &admin.installation_id)? != pending.installation_epoch
        {
            return Err(denied());
        }
        let mut factors = KeySet::read(&raw)?;
        // verify against the key as stored now, not as offered at start
        let id = webauthn_l3::credential_id(&credential).map_err(|_| denied())?;
        let selected = factors
            .keys
            .iter_mut()
            .find(|key| key.credential.id == id)
            .ok_or_else(denied)?;
        let result = rp
            .finish_authentication_with(&credential, &state, &selected.credential)
            .map_err(|_| denied())?;
        if !result.user_verified || result.counter_regressed() {
            return Err(denied());
        }
        selected.credential.update(&result);
        let enrolled_at = selected.enrolled_at;
        let method = authenticator::verify(
            db,
            &admin,
            &mut factors.document,
            assertion.verification_code.as_deref(),
        )?;
        login::update_factor(db, &admin, &pending.snapshot, &factors.encode()?)?;
        let record = Session {
            username: admin.username,
            admin_id: admin.id,
            installation_epoch: pending.installation_epoch,
            installation_id: admin.installation_id,
            credential_id: result.credential_id,
            generation: generation(&factors.document)?.map(str::to_owned),
            enrolled_at,
            authenticated_at: chrono::Utc::now().timestamp(),
        };
        let session = token()?;
        db.set_with_ttl(
            reference("session", &session).as_bytes(),
            &serde_json::to_vec(&record)?,
            Duration::from_secs(SESSION_SECONDS),
        )?;
        mailrs_core_sidestate::families::audit::append(
            db,
            &record.admin_id,
            "management.session.create",
            &record.installation_id,
            method,
            record.authenticated_at,
        )?;
        Ok(session)
    })
    .await?;
    Ok((
        [
            (header::SET_COOKIE, cookie(FLOW, "", 0)),
            (
                header::SET_COOKIE,
                cookie(SESSION, &session, SESSION_SECONDS),
            ),
            (header::CACHE_CONTROL, HeaderValue::from_static("no-store")),
        ],
        StatusCode::NO_CONTENT,
    )
        .into_response())
}
