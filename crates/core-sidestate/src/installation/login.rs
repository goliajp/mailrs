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
