//! Only a factor validated against its current stored version may issue a management session.
use std::io;

use kevy_client::Connection;
use sha2::{Digest, Sha256};

use super::{
    Installation,
    enrollment::{REGISTERED, factor_key},
    factor, load,
};

pub fn registered(db: &mut Connection) -> io::Result<(Installation, Vec<u8>)> {
    let admin = load(db)?;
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
    admin: &Installation,
    snapshot: &[u8],
    updated: &[u8],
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
    factor::replace(db, &key, rev, &value, None)
}

/// Revoke all sessions and unfinished assertions for the named principal.
/// Updating the factor snapshot preserves the passkey and serializes this
/// transition with login commits. A new login uses the new generation.
pub fn revoke_sessions(db: &mut Connection, name: &str) -> io::Result<()> {
    let (admin, raw) = registered(db)?;
    if super::username(name)? != admin.founding_username {
        return Err(io::Error::new(
            io::ErrorKind::NotFound,
            "unknown administrator",
        ));
    }
    revoke(db, &admin, &raw, "installation-owner", "host command")
}

pub fn revoke_own_sessions(db: &mut Connection, id: &str) -> io::Result<()> {
    let (admin, raw) = registered(db)?;
    if admin.founding_admin_id != id {
        return Err(io::Error::new(
            io::ErrorKind::PermissionDenied,
            "unknown administrator",
        ));
    }
    revoke(db, &admin, &raw, id, "management console")
}

fn revoke(
    db: &mut Connection,
    admin: &Installation,
    raw: &[u8],
    actor: &str,
    source: &str,
) -> io::Result<()> {
    let mut doc: serde_json::Map<String, serde_json::Value> = serde_json::from_slice(raw)?;
    doc.insert("session_generation".into(), super::new_id()?.into());
    update_factor(db, admin, &Sha256::digest(raw), &serde_json::to_vec(&doc)?)?;
    crate::families::audit::append(
        db,
        actor,
        "management.sessions.revoke",
        &admin.founding_admin_id,
        source,
        chrono::Utc::now().timestamp(),
    )?;
    Ok(())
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
