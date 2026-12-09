//! One ten-minute first-factor enrollment grant per founding principal.
//! The host generates 32 random bytes. The store retains their digest only.
use std::{io, time::Duration};

use base64::{Engine, engine::general_purpose::URL_SAFE_NO_PAD};
use kevy_client::Connection;
use sha2::{Digest, Sha256};

use super::{
    administrators::{Administrator, lookup},
    factor,
};

fn invalid() -> io::Error {
    io::Error::new(
        io::ErrorKind::PermissionDenied,
        "invalid or expired enrollment grant",
    )
}

pub(super) fn factor_key(record: &Administrator) -> String {
    format!(
        "management:v3:first-factor:{}:{}",
        record.installation_id, record.id
    )
}

// Each transition replaces one value. A permanent factor has no TTL.
const GRANT: u8 = 1;
const CEREMONY: u8 = 2;
const BOUND_GRANT: u8 = 4;
const BOUND_CEREMONY: u8 = 5;

fn pending_prefix(kind: u8, epoch: Option<&str>) -> Vec<u8> {
    match epoch {
        None => vec![kind],
        Some(epoch) => {
            let mut prefix = vec![if kind == GRANT {
                BOUND_GRANT
            } else {
                BOUND_CEREMONY
            }];
            prefix.extend_from_slice(&Sha256::digest(epoch.as_bytes()));
            prefix
        }
    }
}

pub(super) const REGISTERED: u8 = 3;
pub(super) const RESTORED_REGISTRATION: u8 = 6;

pub(super) fn registered_prefix(db: &mut Connection, installation: &str) -> io::Result<Vec<u8>> {
    match db.hget(
        super::login::authority_key(installation).as_bytes(),
        b"factor-epoch",
    )? {
        None => Ok(vec![REGISTERED]),
        Some(epoch) if epoch.is_empty() => Err(io::Error::other("empty factor epoch")),
        Some(epoch) => {
            let mut prefix = vec![RESTORED_REGISTRATION];
            prefix.extend_from_slice(&Sha256::digest(epoch));
            Ok(prefix)
        }
    }
}

fn digest(token: &str) -> io::Result<[u8; 32]> {
    if token.len() != 43 {
        return Err(invalid());
    }
    let bytes = URL_SAFE_NO_PAD.decode(token).map_err(|_| invalid())?;
    if bytes.len() != 32 {
        return Err(invalid());
    }
    Ok(Sha256::digest(bytes).into())
}

/// Reissuing the grant invalidates its predecessor. This host operation is
/// deliberately separate from both administrator login and ordinary mail.
pub fn issue(db: &mut Connection, name: &str, token: &str) -> io::Result<()> {
    let record = lookup(db, name)?;
    let key = factor_key(&record);
    let (rev, previous) = factor::read(db, &key)?;
    if previous.is_some_and(|v| {
        !matches!(
            v.first().copied(),
            Some(GRANT | CEREMONY | BOUND_GRANT | BOUND_CEREMONY)
        )
    }) {
        return Err(invalid());
    }
    store_grant(db, &record, rev, token, None)
}

/// The host can replace an enrolled factor with a one-use enrollment grant.
/// Changing the revision also invalidates pending assertions and live sessions.
pub fn recover(db: &mut Connection, name: &str, token: &str) -> io::Result<()> {
    let record = lookup(db, name)?;
    let key = factor_key(&record);
    let (rev, previous) = factor::read(db, &key)?;
    if !previous.is_some_and(|v| matches!(v.first(), Some(&REGISTERED | &RESTORED_REGISTRATION))) {
        return Err(invalid());
    }
    let row = crate::families::audit::prepare(
        db,
        "installation-owner",
        "management.factor.recover",
        &record.id,
        "host recovery grant issued",
        chrono::Utc::now().timestamp(),
    )?;
    store_grant(db, &record, rev, token, Some(&row))
}

/// Prepare a grant before publishing the newly minted, unreachable administrator ID.
pub(super) fn prime(db: &mut Connection, admin: &Administrator, token: &str) -> io::Result<()> {
    store_grant(db, admin, 0, token, None)
}

fn store_grant(
    db: &mut Connection,
    admin: &Administrator,
    rev: u64,
    token: &str,
    audit: Option<&[u8]>,
) -> io::Result<()> {
    let epoch = super::login::session_epoch(db, &admin.installation_id)?;
    let stored = grant_material(token, epoch.as_deref())?;
    factor::replace(
        db,
        &factor_key(admin),
        rev,
        &stored,
        Some(Duration::from_secs(600)),
        audit,
    )
}

pub(super) fn grant_material(token: &str, epoch: Option<&str>) -> io::Result<Vec<u8>> {
    let mut stored = pending_prefix(GRANT, epoch);
    stored.extend_from_slice(&digest(token)?);
    Ok(stored)
}

/// Replace the host proof with a server-only ceremony. Reissuing the host
/// grant overwrites the same slot, invalidating an unfinished ceremony.
pub fn begin<T>(
    db: &mut Connection,
    name: &str,
    token: &str,
    start: impl FnOnce(&Administrator) -> io::Result<(T, Vec<u8>)>,
) -> io::Result<T> {
    let proof = digest(token)?;
    let record = lookup(db, name)?;
    let key = factor_key(&record);
    let (rev, stored) = factor::read(db, &key)?;
    let epoch = super::login::session_epoch(db, &record.installation_id)?;
    let prefix = pending_prefix(GRANT, epoch.as_deref());
    if stored
        .as_deref()
        .and_then(|v| v.strip_prefix(prefix.as_slice()))
        != Some(proof.as_slice())
    {
        return Err(invalid());
    }
    let (response, state) = start(&record)?;
    let mut saved = pending_prefix(CEREMONY, epoch.as_deref());
    saved.extend_from_slice(&state);
    if factor::read(db, &key)? != (rev, stored) {
        return Err(invalid());
    }
    factor::replace(db, &key, rev, &saved, Some(Duration::from_secs(300)), None)?;
    Ok(response)
}

/// Commit only the first verified factor. The proof and factor are changed
/// together so two concurrent requests cannot both complete enrollment.
/// The ceremony is deleted before `verify` runs: a refused attempt needs a
/// new host grant.
pub fn finish(
    db: &mut Connection,
    name: &str,
    verify: impl FnOnce(&mut Connection, &[u8], &Administrator) -> io::Result<Vec<u8>>,
) -> io::Result<()> {
    let record = lookup(db, name)?;
    let key = factor_key(&record);
    let (rev, stored) = factor::read(db, &key)?;
    let epoch = super::login::session_epoch(db, &record.installation_id)?;
    let prefix = pending_prefix(CEREMONY, epoch.as_deref());
    let state = stored
        .as_deref()
        .and_then(|v| v.strip_prefix(prefix.as_slice()))
        .ok_or_else(invalid)?;
    if factor::take(db, &key)? != (rev, stored.clone()) {
        return Err(invalid());
    }
    let value = verify(db, state, &record)?;
    let mut registered = registered_prefix(db, &record.installation_id)?;
    registered.extend_from_slice(&value);
    if factor::read(db, &key)?.0 != rev {
        return Err(invalid());
    }
    factor::register(
        db,
        &key,
        rev,
        &registered,
        &record.installation_id,
        epoch.as_deref(),
        None,
    )
}
