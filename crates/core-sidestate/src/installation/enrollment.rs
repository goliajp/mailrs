//! One ten-minute first-factor enrollment grant per founding principal.
//! The host generates 32 random bytes. The store retains their digest only.
use std::{io, time::Duration};

use base64::{Engine, engine::general_purpose::URL_SAFE_NO_PAD};
use kevy_client::Connection;
use sha2::{Digest, Sha256};

use super::{Installation, factor, load, username};

fn invalid() -> io::Error {
    io::Error::new(
        io::ErrorKind::PermissionDenied,
        "invalid or expired enrollment grant",
    )
}

fn principal(db: &mut Connection, name: &str) -> io::Result<Installation> {
    let name = username(name)?;
    let record = load(db)?;
    if record.founding_username != name {
        return Err(invalid());
    }
    Ok(record)
}

pub(super) fn factor_key(record: &Installation) -> String {
    format!(
        "management:v3:first-factor:{}:{}",
        record.installation_id, record.founding_admin_id
    )
}

// Each transition replaces one value. A permanent factor has no TTL.
const GRANT: u8 = 1;
const CEREMONY: u8 = 2;
pub(super) const REGISTERED: u8 = 3;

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
    let record = principal(db, name)?;
    let key = factor_key(&record);
    let (rev, previous) = factor::read(db, &key)?;
    if previous.is_some_and(|v| !matches!(v.first().copied(), Some(GRANT | CEREMONY))) {
        return Err(invalid());
    }
    store_grant(db, &key, rev, token)
}

/// The host can replace an enrolled factor with a one-use enrollment grant.
/// Changing the revision also invalidates pending assertions and live sessions.
pub fn recover(db: &mut Connection, name: &str, token: &str) -> io::Result<()> {
    let record = principal(db, name)?;
    let key = factor_key(&record);
    let (rev, previous) = factor::read(db, &key)?;
    if !previous.is_some_and(|v| v.first() == Some(&REGISTERED)) {
        return Err(invalid());
    }
    store_grant(db, &key, rev, token)?;
    crate::families::audit::append(
        db,
        "installation-owner",
        "management.factor.recover",
        &record.founding_admin_id,
        "host recovery grant issued",
        chrono::Utc::now().timestamp(),
    )
}

fn store_grant(db: &mut Connection, key: &str, rev: u64, token: &str) -> io::Result<()> {
    let mut stored = vec![GRANT];
    stored.extend_from_slice(&digest(token)?);
    factor::replace(db, key, rev, &stored, Some(Duration::from_secs(600)))
}

/// Replace the host proof with a server-only ceremony. Reissuing the host
/// grant overwrites the same slot, invalidating an unfinished ceremony.
pub fn begin<T>(
    db: &mut Connection,
    name: &str,
    token: &str,
    start: impl FnOnce(&Installation) -> io::Result<(T, Vec<u8>)>,
) -> io::Result<T> {
    let proof = digest(token)?;
    let record = principal(db, name)?;
    let key = factor_key(&record);
    let (rev, stored) = factor::read(db, &key)?;
    if stored.as_deref().and_then(|v| v.strip_prefix(&[GRANT])) != Some(proof.as_slice()) {
        return Err(invalid());
    }
    let (response, state) = start(&record)?;
    let mut saved = vec![CEREMONY];
    saved.extend_from_slice(&state);
    if factor::read(db, &key)? != (rev, stored) {
        return Err(invalid());
    }
    factor::replace(db, &key, rev, &saved, Some(Duration::from_secs(300)))?;
    Ok(response)
}

/// Commit only the first verified factor. The proof and factor are changed
/// together so two concurrent requests cannot both complete enrollment.
pub fn finish(
    db: &mut Connection,
    name: &str,
    verify: impl FnOnce(&[u8], &Installation) -> io::Result<Vec<u8>>,
) -> io::Result<()> {
    let record = principal(db, name)?;
    let key = factor_key(&record);
    let (rev, stored) = factor::read(db, &key)?;
    let state = stored
        .as_deref()
        .and_then(|v| v.strip_prefix(&[CEREMONY]))
        .ok_or_else(invalid)?;
    let value = verify(state, &record)?;
    let mut registered = vec![REGISTERED];
    registered.extend_from_slice(&value);
    if factor::read(db, &key)? != (rev, stored) {
        return Err(invalid());
    }
    factor::replace(db, &key, rev, &registered, None)
}
