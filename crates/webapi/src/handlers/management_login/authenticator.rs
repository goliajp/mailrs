//! An optional second proof after a verified administrator passkey.
use super::*;
use crate::handlers::totp_util::{build_totp, generate_secret};
use axum::Extension;

#[derive(Serialize, Deserialize)]
struct Authenticator {
    secret: String,
    last_step: u64,
    backup_hashes: Vec<String>,
}

impl Authenticator {
    fn consume(&mut self, code: &str) -> io::Result<&'static str> {
        if code.len() == 6 && code.bytes().all(|c| c.is_ascii_digit()) {
            let step = build_totp(&self.secret, "administrator")
                .map_err(io::Error::other)?
                .check_current(code)
                .filter(|step| *step > self.last_step)
                .ok_or_else(denied)?;
            self.last_step = step;
            Ok("passkey+totp")
        } else {
            if code.len() != 32 || !code.bytes().all(|c| c.is_ascii_hexdigit()) {
                return Err(denied());
            }
            let digest = hex::encode(Sha256::digest(code.to_ascii_lowercase().as_bytes()));
            let index = self
                .backup_hashes
                .iter()
                .position(|h| *h == digest)
                .ok_or_else(denied)?;
            self.backup_hashes.remove(index);
            Ok("passkey+backup-code")
        }
    }
}

pub(super) fn verify(
    db: &mut Connection,
    admin: &ManagementAdministrator,
    document: &mut Value,
    code: Option<&str>,
) -> io::Result<&'static str> {
    if let Some(entry) = document.get_mut("totp") {
        let mut factor: Authenticator = serde_json::from_value(entry.clone())?;
        let code = code.ok_or_else(denied)?.trim();
        // Only the verified passkey holder or their recent management session can reach this counter.
        let key = format!(
            "management:v3:factor-attempt:{}:{}:{}",
            admin.installation_id,
            admin.id,
            chrono::Utc::now().timestamp() / 300
        );
        let mut tx = db.multi()?;
        tx.incr(key.as_bytes())?;
        tx.queue(&[b"EXPIRE", key.as_bytes(), b"600"])?;
        let mut replies = tx.exec_typed()?;
        let count = replies.next_int()?;
        if replies.next_int()? != 1 {
            return Err(io::Error::other("factor attempt counter unavailable"));
        }
        if count > 5 {
            return Err(io::Error::new(
                io::ErrorKind::WouldBlock,
                "too many factor attempts",
            ));
        }
        let method = factor.consume(code)?;
        db.del(&[key.as_bytes()])?;
        *entry = serde_json::to_value(factor)?;
        return Ok(method);
    }
    Ok("passkey")
}

#[derive(Serialize, Deserialize)]
struct Setup {
    secret: String,
    snapshot: Vec<u8>,
}

pub(crate) async fn start(
    _: RecentManagement,
    Extension(session): Extension<Session>,
    headers: HeaderMap,
) -> Result<Response, StatusCode> {
    let cookie = read_cookie(&headers, SESSION)?;
    let body = store(move |db| {
        let (_, keys, snapshot) = devices::load(db, &session)?;
        if keys.document.get("totp").is_some() {
            return Err(io::Error::new(
                io::ErrorKind::AlreadyExists,
                "already enrolled",
            ));
        }
        let secret = generate_secret();
        let flow = token()?;
        let setup = Setup {
            secret: secret.clone(),
            snapshot,
        };
        db.set_with_ttl(
            reference("totp-setup", &format!("{cookie}.{flow}")).as_bytes(),
            &serde_json::to_vec(&setup)?,
            Duration::from_secs(300),
        )?;
        Ok(json!({"flow":flow,"secret":secret}))
    })
    .await?;
    Ok(([(header::CACHE_CONTROL, "no-store")], Json(body)).into_response())
}

#[derive(Deserialize)]
pub(crate) struct Confirmation {
    flow: String,
    code: String,
}

pub(crate) async fn finish(
    _: RecentManagement,
    Extension(session): Extension<Session>,
    headers: HeaderMap,
    Json(input): Json<Confirmation>,
) -> Result<Response, StatusCode> {
    let cookie = read_cookie(&headers, SESSION)?;
    if input.flow.len() != 43 {
        return Err(StatusCode::BAD_REQUEST);
    }
    let codes = store(move |db| {
        let key = reference("totp-setup", &format!("{cookie}.{}", input.flow));
        let setup: Setup = serde_json::from_slice(&take(db, &key)?.ok_or_else(denied)?)?;
        let (admin, mut keys, snapshot) = devices::load(db, &session)?;
        if snapshot != setup.snapshot || keys.document.get("totp").is_some() {
            return Err(denied());
        }
        let mut factor = Authenticator {
            secret: setup.secret,
            last_step: 0,
            backup_hashes: Vec::new(),
        };
        match factor.consume(input.code.trim()) {
            Ok(_) => (),
            Err(e) if e.kind() == io::ErrorKind::PermissionDenied => return Ok(None),
            Err(e) => return Err(e),
        }
        let codes: Vec<_> = (0..8)
            .map(|_| uuid::Uuid::new_v4().simple().to_string())
            .collect();
        factor.backup_hashes = codes
            .iter()
            .map(|c| hex::encode(Sha256::digest(c.as_bytes())))
            .collect();
        keys.document["totp"] = serde_json::to_value(factor)?;
        keys.document["session_generation"] = token()?.into();
        login::change_authenticator(
            db,
            &admin,
            &snapshot,
            &keys.encode()?,
            session.installation_epoch.as_deref(),
            "management.totp.enable",
            "",
        )?;
        Ok(Some(codes))
    })
    .await?
    .ok_or(StatusCode::UNPROCESSABLE_ENTITY)?;
    Ok((
        [(header::CACHE_CONTROL, "no-store")],
        Json(json!({"backup_codes":codes})),
    )
        .into_response())
}

#[derive(Deserialize)]
pub(crate) struct Removal {
    code: String,
}

pub(crate) async fn remove(
    _: RecentManagement,
    Extension(session): Extension<Session>,
    Json(input): Json<Removal>,
) -> Result<StatusCode, StatusCode> {
    let removed = store(move |db| {
        let (admin, mut keys, snapshot) = devices::load(db, &session)?;
        if keys.document.get("totp").is_none() {
            return Err(denied());
        }
        match verify(db, &admin, &mut keys.document, Some(&input.code)) {
            Ok(_) => (),
            Err(e) if e.kind() == io::ErrorKind::PermissionDenied => return Ok(false),
            Err(e) => return Err(e),
        }
        keys.document
            .as_object_mut()
            .ok_or_else(denied)?
            .remove("totp");
        keys.document["session_generation"] = token()?.into();
        login::change_authenticator(
            db,
            &admin,
            &snapshot,
            &keys.encode()?,
            session.installation_epoch.as_deref(),
            "management.totp.disable",
            "",
        )?;
        Ok(true)
    })
    .await?;
    if removed {
        Ok(StatusCode::NO_CONTENT)
    } else {
        Err(StatusCode::UNPROCESSABLE_ENTITY)
    }
}
