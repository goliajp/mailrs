//! Self-service management of a named administrator's passkeys.
use super::passkeys::{self, EnrolledKey, KeySet, MAX_KEYS};
use super::*;
use crate::handlers::management_enrollment::browser_options;
use axum::extract::{Extension, Path};
use webauthn_l3::{Passkey, PendingRegistration};

fn fingerprint(key: &Passkey) -> String {
    hex::encode(Sha256::digest(&key.id))
}

pub(super) fn load(
    db: &mut Connection,
    session: &Session,
) -> io::Result<(ManagementAdministrator, KeySet, Vec<u8>)> {
    let (admin, raw) = login::registered(db, &session.username)?;
    let factors = KeySet::read(&raw)?;
    if admin.id != session.admin_id
        || admin.installation_id != session.installation_id
        || generation(&factors.document)? != session.generation.as_deref()
        || !factors.keys.iter().any(|k| {
            k.credential.id == session.credential_id && k.enrolled_at == session.enrolled_at
        })
    {
        return Err(denied());
    }
    Ok((admin, factors, Sha256::digest(raw).to_vec()))
}

pub(crate) async fn list(
    Extension(session): Extension<Session>,
) -> Result<Json<Value>, StatusCode> {
    store(move |db| {
        let (_, factors, _) = load(db, &session)?;
        Ok(Json(json!({"totp_enabled": factors.document.get("totp").is_some(), "items": factors.keys.iter().map(|k| json!({
            "id":fingerprint(&k.credential), "label":k.label, "enrolled_at":k.enrolled_at,
            "current":k.credential.id == session.credential_id
        })).collect::<Vec<_>>() })))
    })
    .await
}

#[derive(Deserialize)]
pub(crate) struct Add {
    label: String,
}

#[derive(Serialize, Deserialize)]
struct Ceremony {
    label: String,
    snapshot: Vec<u8>,
    // the `webauthn_l3` JSON form of the pending registration
    registration: String,
}

pub(crate) async fn start(
    Extension(session): Extension<Session>,
    headers: HeaderMap,
    Json(req): Json<Add>,
) -> Result<Json<Value>, StatusCode> {
    let label = req.label.trim().to_owned();
    if label.is_empty() || label.chars().count() > 80 || label.chars().any(char::is_control) {
        return Err(StatusCode::BAD_REQUEST);
    }
    let rp = relying_party(&headers)?;
    let cookie = read_cookie(&headers, SESSION)?;
    store(move |db| {
        let (admin, factors, snapshot) = load(db, &session)?;
        if factors.keys.len() >= MAX_KEYS {
            return Err(io::Error::new(
                io::ErrorKind::AlreadyExists,
                "passkey limit reached",
            ));
        }
        let user_id = URL_SAFE_NO_PAD.decode(admin.id).map_err(io::Error::other)?;
        let exclude: Vec<Vec<u8>> = factors
            .keys
            .iter()
            .map(|k| k.credential.id.clone())
            .collect();
        let (options, registration) = rp
            .start_registration(&user_id, &admin.username, &admin.username, &exclude)
            .map_err(io::Error::other)?;
        let flow = token()?;
        db.set_with_ttl(
            reference("add-passkey", &format!("{cookie}.{flow}")).as_bytes(),
            &serde_json::to_vec(&Ceremony {
                label,
                snapshot,
                registration: registration.to_json(),
            })?,
            Duration::from_secs(120),
        )?;
        Ok(Json(
            json!({"flow":flow, "options":browser_options(&options)?}),
        ))
    })
    .await
}

#[derive(Deserialize)]
pub(crate) struct Complete {
    flow: String,
    credential: Value,
}

pub(crate) async fn finish(
    Extension(session): Extension<Session>,
    headers: HeaderMap,
    Json(req): Json<Complete>,
) -> Result<StatusCode, StatusCode> {
    let rp = relying_party(&headers)?;
    let cookie = read_cookie(&headers, SESSION)?;
    if req.flow.len() != 43 {
        return Err(StatusCode::BAD_REQUEST);
    }
    let response = serde_json::to_vec(&req.credential).map_err(|_| StatusCode::BAD_REQUEST)?;
    store(move |db| {
        let flow_key = reference("add-passkey", &format!("{cookie}.{}", req.flow));
        // taken before verifying: a flow is used at most once
        let saved: Ceremony = serde_json::from_slice(&take(db, &flow_key)?.ok_or_else(denied)?)?;
        let pending =
            PendingRegistration::from_json(saved.registration.as_bytes()).map_err(|_| denied())?;
        let (admin, mut factors, snapshot) = load(db, &session)?;
        if snapshot != saved.snapshot || factors.keys.len() >= MAX_KEYS {
            return Err(denied());
        }
        let credential = passkeys::register(db, &rp, &response, &pending)?;
        let id = fingerprint(&credential);
        factors.keys.push(EnrolledKey {
            credential,
            enrolled_at: chrono::Utc::now().timestamp(),
            label: saved.label,
        });
        login::change_passkeys(
            db,
            &admin,
            &snapshot,
            &factors.encode()?,
            session.installation_epoch.as_deref(),
            true,
            &id,
        )?;
        Ok(StatusCode::CREATED)
    })
    .await
}

pub(crate) async fn remove(
    Extension(session): Extension<Session>,
    Path(id): Path<String>,
) -> Result<StatusCode, StatusCode> {
    store(move |db| {
        let (admin, mut factors, snapshot) = load(db, &session)?;
        let Some(index) = factors
            .keys
            .iter()
            .position(|k| fingerprint(&k.credential) == id)
        else {
            return Ok(StatusCode::NOT_FOUND);
        };
        if factors.keys.len() == 1 {
            return Ok(StatusCode::CONFLICT);
        }
        factors.keys.remove(index);
        login::change_passkeys(
            db,
            &admin,
            &snapshot,
            &factors.encode()?,
            session.installation_epoch.as_deref(),
            false,
            &id,
        )?;
        Ok(StatusCode::NO_CONTENT)
    })
    .await
}
