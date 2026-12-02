//! One ten-minute first-factor enrollment grant per founding principal.
//! The host generates 32 random bytes. The store retains their digest only.
use std::io;

use base64::{Engine, engine::general_purpose::URL_SAFE_NO_PAD};
use kevy_client::Connection;
use sha2::{Digest, Sha256};

use super::{Installation, KEY, username};

fn invalid() -> io::Error {
    io::Error::new(
        io::ErrorKind::PermissionDenied,
        "invalid or expired enrollment grant",
    )
}

fn principal(db: &mut Connection, name: &str) -> io::Result<Installation> {
    let name = username(name)?;
    let data = db.get(KEY)?.ok_or_else(invalid)?;
    let record: Installation = serde_json::from_slice(&data)?;
    if record.founding_username != name {
        return Err(invalid());
    }
    Ok(record)
}

fn factor_key(record: &Installation) -> String {
    format!(
        "management:v3:first-factor:{}:{}",
        record.installation_id, record.founding_admin_id
    )
}

// Each transition replaces one value. A permanent factor has no TTL.
const GRANT: u8 = 1;
const CEREMONY: u8 = 2;
const REGISTERED: u8 = 3;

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
    let mut stored = vec![GRANT];
    stored.extend_from_slice(&digest(token)?);
    db.watch(&[key.as_bytes()])?;
    if db
        .get(key.as_bytes())?
        .is_some_and(|previous| !matches!(previous.first().copied(), Some(GRANT | CEREMONY)))
    {
        db.unwatch()?;
        return Err(invalid());
    }
    let mut txn = db.multi()?;
    txn.queue(&[b"SET", key.as_bytes(), &stored, b"EX", b"600"])?;
    let mut result = txn.exec_watched_typed()?.ok_or_else(invalid)?;
    result.next_ok()?;
    Ok(())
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
    db.watch(&[key.as_bytes()])?;
    if db
        .get(key.as_bytes())?
        .as_deref()
        .and_then(|v| v.strip_prefix(&[GRANT]))
        != Some(proof.as_slice())
    {
        db.unwatch()?;
        return Err(invalid());
    }
    let (response, state) = match start(&record) {
        Ok(value) => value,
        Err(error) => {
            db.unwatch()?;
            return Err(error);
        }
    };
    let mut saved = vec![CEREMONY];
    saved.extend_from_slice(&state);
    let mut txn = db.multi()?;
    txn.queue(&[b"SET", key.as_bytes(), &saved, b"XX", b"EX", b"300"])?;
    let mut result = txn.exec_watched_typed()?.ok_or_else(invalid)?;
    if !result.next_ok_or_nil()? {
        return Err(invalid());
    }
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
    db.watch(&[key.as_bytes()])?;
    let state = db.get(key.as_bytes())?;
    let Some(state) = state.as_deref().and_then(|s| s.strip_prefix(&[CEREMONY])) else {
        db.unwatch()?;
        return Err(invalid());
    };
    let value = match verify(state, &record) {
        Ok(value) => value,
        Err(error) => {
            db.unwatch()?;
            return Err(error);
        }
    };
    let mut registered = vec![REGISTERED];
    registered.extend_from_slice(&value);
    let mut txn = db.multi()?;
    txn.queue(&[b"SET", key.as_bytes(), &registered, b"XX"])?;
    let mut result = txn.exec_watched_typed()?.ok_or_else(invalid)?;
    if !result.next_ok_or_nil()? {
        return Err(invalid());
    }
    Ok(())
}
