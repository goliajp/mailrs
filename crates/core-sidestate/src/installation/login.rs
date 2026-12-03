//! Only a factor validated against its current stored version may issue a management session.
use std::io;

use kevy_client::Connection;
use sha2::{Digest, Sha256};

use super::{
    administrators::{Administrator, lookup},
    enrollment::{factor_key, registered_prefix},
    factor,
};

pub fn registered(db: &mut Connection, name: &str) -> io::Result<(Administrator, Vec<u8>)> {
    let admin = lookup(db, name)?;
    let value = factor::read(db, &factor_key(&admin))?
        .1
        .ok_or_else(|| io::Error::new(io::ErrorKind::PermissionDenied, "no enrolled factor"))?;
    let prefix = registered_prefix(db, &admin.installation_id)?;
    let factor = value
        .strip_prefix(prefix.as_slice())
        .ok_or_else(|| io::Error::new(io::ErrorKind::PermissionDenied, "no enrolled factor"))?;
    Ok((admin, factor.to_vec()))
}

/// The authentication library compares the assertion counter to its snapshot
/// from the start of login. The snapshot must still be current at commit.
pub fn update_factor(
    db: &mut Connection,
    admin: &Administrator,
    snapshot: &[u8],
    updated: &[u8],
) -> io::Result<()> {
    commit_factor(db, admin, snapshot, updated, None)
}

fn commit_factor(
    db: &mut Connection,
    admin: &Administrator,
    snapshot: &[u8],
    updated: &[u8],
    audit: Option<&[u8]>,
) -> io::Result<()> {
    let key = factor_key(admin);
    let prefix = registered_prefix(db, &admin.installation_id)?;
    let (rev, value) = factor::read(db, &key)?;
    if !value
        .as_deref()
        .and_then(|v| v.strip_prefix(prefix.as_slice()))
        .is_some_and(|v| Sha256::digest(v).as_slice() == snapshot)
    {
        return Err(io::Error::new(
            io::ErrorKind::PermissionDenied,
            "factor changed",
        ));
    }
    let mut value = prefix;
    value.extend_from_slice(updated);
    factor::replace(db, &key, rev, &value, None, audit)
}

/// Add or retire an authenticator only against the snapshot and installation
/// epoch the administrator authorized. Commit its audit fact in the same edit.
pub fn change_passkeys(
    db: &mut Connection,
    admin: &Administrator,
    snapshot: &[u8],
    updated: &[u8],
    epoch: Option<&str>,
    added: bool,
    fingerprint: &str,
) -> io::Result<()> {
    let action = if added {
        "management.passkey.add"
    } else {
        "management.passkey.remove"
    };
    change_authenticator(db, admin, snapshot, updated, epoch, action, fingerprint)
}

pub fn change_authenticator(
    db: &mut Connection,
    admin: &Administrator,
    snapshot: &[u8],
    updated: &[u8],
    epoch: Option<&str>,
    action: &str,
    detail: &str,
) -> io::Result<()> {
    let key = factor_key(admin);
    let prefix = registered_prefix(db, &admin.installation_id)?;
    let (revision, value) = factor::read(db, &key)?;
    if !value
        .as_deref()
        .and_then(|v| v.strip_prefix(prefix.as_slice()))
        .is_some_and(|v| Sha256::digest(v).as_slice() == snapshot)
    {
        return Err(io::Error::new(
            io::ErrorKind::PermissionDenied,
            "factor changed",
        ));
    }
    let fact = crate::families::audit::prepare(
        db,
        &admin.id,
        action,
        &admin.id,
        detail,
        chrono::Utc::now().timestamp(),
    )?;
    let mut registered = prefix;
    registered.extend_from_slice(updated);
    factor::register(
        db,
        &key,
        revision,
        &registered,
        &admin.installation_id,
        epoch,
        Some(&fact),
    )
}

/// Revoke all sessions and unfinished assertions for the named principal.
/// Updating the factor snapshot preserves the passkey and serializes this
/// transition with login commits. A new login uses the new generation.
pub fn revoke_sessions(db: &mut Connection, name: &str) -> io::Result<()> {
    let (admin, raw) = registered(db, name)?;
    revoke(db, &admin, &raw, "installation-owner", "host command")
}

pub fn revoke_own_sessions(db: &mut Connection, name: &str, id: &str) -> io::Result<()> {
    let (admin, raw) = registered(db, name)?;
    if admin.id != id {
        return Err(io::Error::new(
            io::ErrorKind::PermissionDenied,
            "unknown administrator",
        ));
    }
    revoke(db, &admin, &raw, id, "management console")
}

fn revoke(
    db: &mut Connection,
    admin: &Administrator,
    raw: &[u8],
    actor: &str,
    source: &str,
) -> io::Result<()> {
    let mut doc: serde_json::Map<String, serde_json::Value> = serde_json::from_slice(raw)?;
    doc.insert("session_generation".into(), super::new_id()?.into());
    let row = crate::families::audit::prepare(
        db,
        actor,
        "management.sessions.revoke",
        &admin.id,
        source,
        chrono::Utc::now().timestamp(),
    )?;
    commit_factor(
        db,
        admin,
        &Sha256::digest(raw),
        &serde_json::to_vec(&doc)?,
        Some(&row),
    )
}

pub(super) fn authority_key(installation_id: &str) -> String {
    format!("{{admin:audit_log}}:management:v3:authority:{installation_id}")
}

/// An installation predating the first recovery has no epoch. Restoring a
/// backup sets a new one before its web service can accept management cookies.
pub fn session_epoch(db: &mut Connection, installation_id: &str) -> io::Result<Option<String>> {
    db.hget(authority_key(installation_id).as_bytes(), b"session-epoch")?
        .map(|bytes| String::from_utf8(bytes).map_err(io::Error::other))
        .transpose()
}

pub fn after_restore(db: &mut Connection) -> io::Result<()> {
    let installation = match super::load(db) {
        Ok(record) => record,
        Err(error) if error.kind() == io::ErrorKind::NotFound => return Ok(()),
        Err(error) => return Err(error),
    };
    let id = installation.installation_id;
    let previous = session_epoch(db, &id)?;
    let next = super::new_id()?;
    let fact = crate::families::audit::prepare(
        db,
        "installation-owner",
        "management.sessions.restore",
        &id,
        "invalidate pre-restore management sessions and passkeys",
        chrono::Utc::now().timestamp(),
    )?;
    // Rotate both epochs atomically. Routine kit activation rotates sessions only.
    // A restored snapshot can contain an authenticator retired after backup.
    const ROTATE: &[u8] = br#"
if (redis.call('HGET', KEYS[1], 'session-epoch') or '') ~= ARGV[1] then return 0 end
local n = redis.call('LPUSH', KEYS[2], ARGV[3])
redis.call('HSET', KEYS[1], 'session-epoch', ARGV[2], 'factor-epoch', ARGV[2], 'service-epoch', ARGV[2])
if n > tonumber(ARGV[4]) then redis.call('LTRIM', KEYS[2], 0, ARGV[5]) end
return 1"#;
    use crate::{families::audit::CAP, keys::admin::AUDIT_LOG};
    let response = db.pipeline(|p| {
        p.cmd(&[
            b"EVAL",
            ROTATE,
            b"2",
            authority_key(&id).as_bytes(),
            AUDIT_LOG,
            previous.as_deref().unwrap_or_default().as_bytes(),
            next.as_bytes(),
            &fact,
            (CAP + CAP / 10).to_string().as_bytes(),
            (CAP - 1).to_string().as_bytes(),
        ]);
    })?;
    match response.as_slice() {
        [kevy_client::Reply::Int(1)] => Ok(()),
        _ => Err(io::Error::other(
            "could not invalidate restored management authentication",
        )),
    }
}

pub fn host_after_restore() -> std::process::ExitCode {
    match super::store().and_then(|mut db| after_restore(&mut db)) {
        Ok(()) => std::process::ExitCode::SUCCESS,
        Err(error) => {
            eprintln!("Cannot invalidate restored management sessions: {error}");
            std::process::ExitCode::FAILURE
        }
    }
}

pub fn host_revoke_sessions(name: &str) -> std::process::ExitCode {
    match super::store().and_then(|mut db| revoke_sessions(&mut db, name)) {
        Ok(()) => std::process::ExitCode::SUCCESS,
        Err(err) => {
            eprintln!("Session revocation failed: {err}");
            std::process::ExitCode::FAILURE
        }
    }
}
