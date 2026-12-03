//! A service secret is returned once. Its digest locates a mailbox grant;
//! rotation or revocation updates that grant before any subsequent use.
use super::*;
use base64::{Engine, engine::general_purpose::URL_SAFE_NO_PAD};
use sha2::{Digest, Sha256};

#[derive(Debug, Deserialize, Serialize)]
pub(super) struct Credential {
    pub id: String,
    digest: String,
}

#[derive(Deserialize, Serialize)]
struct Index {
    installation: String,
    owner: AccountIdentity,
    address: String,
    grant_id: String,
}

pub struct Access {
    pub grant: Grant,
    pub address: String,
    pub credential_id: String,
}

fn reference(secret: &str) -> String {
    URL_SAFE_NO_PAD.encode(Sha256::digest(secret.as_bytes()))
}

fn active_service(
    db: &mut Connection,
    installation: &str,
    grant: &Grant,
) -> io::Result<(String, Vec<u8>)> {
    if grant.revoked_at.is_some()
        || grant.expires_at <= chrono::Utc::now().timestamp()
        || grant.owner_epoch != owner_epoch(db, installation, grant.owner)?
        || grant.epoch != restore_epoch(db, installation)?
    {
        return Err(io::ErrorKind::PermissionDenied.into());
    }
    let dir = services::directory(installation);
    let raw = db
        .hget(dir.as_bytes(), grant.service_id.as_bytes())?
        .ok_or(io::ErrorKind::PermissionDenied)?;
    if services::decode(grant.service_id.as_bytes(), &raw)?
        .retired_at
        .is_some()
    {
        return Err(io::ErrorKind::PermissionDenied.into());
    }
    Ok((dir, raw))
}

pub fn rotate(
    db: &mut Connection,
    owner: AccountIdentity,
    address: &str,
    id: &str,
    previous: Option<&str>,
) -> io::Result<(String, String)> {
    let installation = load(db)?.installation_id;
    let dir = directory(&installation, owner);
    let before = db
        .hget(dir.as_bytes(), id.as_bytes())?
        .ok_or(io::ErrorKind::NotFound)?;
    let mut grant = decode(id.as_bytes(), owner, &before)?;
    if grant.credential_id() != previous {
        return Err(io::ErrorKind::AlreadyExists.into());
    }
    let (service_dir, service) = active_service(db, &installation, &grant)?;
    let credential_id = super::super::new_id()?;
    let mut bytes = [0u8; 32];
    getrandom::fill(&mut bytes).map_err(|_| io::Error::other("system randomness unavailable"))?;
    let secret = format!("ms_{}", URL_SAFE_NO_PAD.encode(bytes));
    let digest = reference(&secret);
    let index = Index {
        installation,
        owner,
        address: address.to_owned(),
        grant_id: id.into(),
    };
    let key = format!("management:v3:service-secret:{digest}");
    // The index only authorizes a request if its digest also matches the current
    // grant. A failed CAS leaves an inert entry until the consent expires.
    let ttl = grant
        .expires_at
        .saturating_sub(chrono::Utc::now().timestamp());
    if ttl <= 0 {
        return Err(io::ErrorKind::PermissionDenied.into());
    }
    let bytes = serde_json::to_vec(&index)?;
    match db
        .pipeline(|p| {
            p.cmd(&[
                b"SET",
                key.as_bytes(),
                &bytes,
                b"EX",
                ttl.to_string().as_bytes(),
                b"NX",
            ]);
        })?
        .as_slice()
    {
        [kevy_client::Reply::Simple(ok)] if ok == b"OK" => (),
        _ => return Err(io::Error::other("could not reserve service credential")),
    }
    grant.credential = Some(Credential {
        id: credential_id.clone(),
        digest,
    });
    let details = serde_json::json!({
        "service_id": grant.service_id, "credential_id": credential_id, "previous": previous,
    });
    let fact = audit::prepare(
        db,
        &owner.principal_id.0.to_string(),
        "service.credential.rotate",
        id,
        &details.to_string(),
        chrono::Utc::now().timestamp(),
    )?;
    if !change_guarded_field(
        db,
        dir.as_bytes(),
        id,
        Some(&before),
        Some(&serde_json::to_vec(&grant)?),
        &fact,
        Some((
            service_dir.as_bytes(),
            grant.service_id.as_bytes(),
            &service,
        )),
    )? {
        return Err(io::ErrorKind::AlreadyExists.into());
    }
    Ok((credential_id, secret))
}

pub fn resolve(db: &mut Connection, secret: &str) -> io::Result<Access> {
    if secret.len() != 46 || !secret.starts_with("ms_") {
        return Err(io::ErrorKind::PermissionDenied.into());
    }
    let digest = reference(secret);
    let key = format!("management:v3:service-secret:{digest}");
    let raw = db
        .get(key.as_bytes())?
        .ok_or(io::ErrorKind::PermissionDenied)?;
    let index: Index = serde_json::from_slice(&raw)?;
    if load(db)?.installation_id != index.installation {
        return Err(io::ErrorKind::PermissionDenied.into());
    }
    let dir = directory(&index.installation, index.owner);
    let raw = db
        .hget(dir.as_bytes(), index.grant_id.as_bytes())?
        .ok_or(io::ErrorKind::PermissionDenied)?;
    let grant = decode(index.grant_id.as_bytes(), index.owner, &raw)?;
    let cred = grant
        .credential
        .as_ref()
        .filter(|cred| cred.digest == digest)
        .ok_or(io::ErrorKind::PermissionDenied)?;
    let credential_id = cred.id.clone();
    active_service(db, &index.installation, &grant)?;
    Ok(Access {
        grant,
        address: index.address,
        credential_id,
    })
}
