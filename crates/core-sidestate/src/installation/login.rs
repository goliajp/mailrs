//! Only a factor validated against its current stored version may issue a management session.
use std::io;

use kevy_client::Connection;
use sha2::{Digest, Sha256};

use super::{
    administrators::{Administrator, lookup},
    enrollment::{REGISTERED, factor_key},
    factor,
};

pub fn registered(db: &mut Connection, name: &str) -> io::Result<(Administrator, Vec<u8>)> {
    let admin = lookup(db, name)?;
    let value = factor::read(db, &factor_key(&admin))?
        .1
        .ok_or_else(|| io::Error::new(io::ErrorKind::PermissionDenied, "no enrolled factor"))?;
    let factor = value
        .strip_prefix(&[REGISTERED])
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
    let (rev, value) = factor::read(db, &key)?;
    if !value
        .as_deref()
        .and_then(|v| v.strip_prefix(&[REGISTERED]))
        .is_some_and(|v| Sha256::digest(v).as_slice() == snapshot)
    {
        return Err(io::Error::new(
            io::ErrorKind::PermissionDenied,
            "factor changed",
        ));
    }
    let mut value = vec![REGISTERED];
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
    let key = factor_key(admin);
    let (revision, value) = factor::read(db, &key)?;
    if !value
        .as_deref()
        .and_then(|v| v.strip_prefix(&[REGISTERED]))
        .is_some_and(|v| Sha256::digest(v).as_slice() == snapshot)
    {
        return Err(io::Error::new(
            io::ErrorKind::PermissionDenied,
            "factor changed",
        ));
    }
    let action = if added {
        "management.passkey.add"
    } else {
        "management.passkey.remove"
    };
    let fact = crate::families::audit::prepare(
        db,
        &admin.id,
        action,
        &admin.id,
        fingerprint,
        chrono::Utc::now().timestamp(),
    )?;
    let mut registered = vec![REGISTERED];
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
        "invalidate pre-restore management sessions",
        chrono::Utc::now().timestamp(),
    )?;
    if super::change_audited_field(
        db,
        authority_key(&id).as_bytes(),
        "session-epoch",
        previous.as_ref().map(|s| s.as_bytes()),
        Some(next.as_bytes()),
        &fact,
    )? {
        Ok(())
    } else {
        Err(io::Error::other(
            "installation session epoch changed concurrently",
        ))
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
