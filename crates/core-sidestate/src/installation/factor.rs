//! A one-entry stream implements a versioned factor slot. An explicit XADD
//! ID must exceed the latest ID, including for simultaneous connections.
use super::new_id;
use kevy_client::{Connection, Reply};
use std::{io, time::Duration};

fn malformed() -> io::Error {
    io::Error::new(io::ErrorKind::InvalidData, "invalid factor revision")
}
fn conflict() -> io::Error {
    io::Error::new(io::ErrorKind::PermissionDenied, "factor changed")
}
fn latest(db: &mut Connection, key: &str) -> io::Result<Option<(u64, Vec<u8>)>> {
    let stream = format!("{key}:revision");
    let replies = db.pipeline(|p| {
        p.cmd(&[b"XREVRANGE", stream.as_bytes(), b"+", b"-", b"COUNT", b"1"]);
    })?;
    let [Reply::Array(rows)] = replies.as_slice() else {
        return Err(malformed());
    };
    if rows.is_empty() {
        return Ok(None);
    }
    let [Reply::Array(row)] = rows.as_slice() else {
        return Err(malformed());
    };
    let [Reply::Bulk(id), Reply::Array(fields)] = row.as_slice() else {
        return Err(malformed());
    };
    let [Reply::Bulk(field), Reply::Bulk(value)] = fields.as_slice() else {
        return Err(malformed());
    };
    if field != b"state" {
        return Err(malformed());
    }
    let revision = std::str::from_utf8(id)
        .ok()
        .and_then(|s| s.strip_suffix("-0"))
        .and_then(|s| s.parse().ok())
        .ok_or_else(malformed)?;
    Ok(Some((revision, value.clone())))
}

pub(super) fn read(db: &mut Connection, key: &str) -> io::Result<(u64, Option<Vec<u8>>)> {
    let Some((revision, value)) = latest(db, key)? else {
        return Ok((0, db.get(key.as_bytes())?));
    };
    let material = match value.split_first() {
        Some((0, suffix)) => {
            let id = std::str::from_utf8(suffix).map_err(|_| malformed())?;
            db.get(format!("{key}:pending:{id}").as_bytes())?
        }
        Some((&super::enrollment::REGISTERED, _)) => Some(value),
        _ => return Err(malformed()),
    };
    Ok((revision, material))
}

pub(super) fn replace(
    db: &mut Connection,
    key: &str,
    revision: u64,
    data: &[u8],
    ttl: Option<Duration>,
) -> io::Result<()> {
    let stream = format!("{key}:revision");
    let next = revision.checked_add(1).ok_or_else(malformed)?;
    let id = format!("{next}-0");
    let mut pointer = vec![0];
    let value = if let Some(ttl) = ttl {
        let suffix = new_id()?;
        db.set_with_ttl(format!("{key}:pending:{suffix}").as_bytes(), data, ttl)?;
        pointer.extend_from_slice(suffix.as_bytes());
        &pointer
    } else {
        data
    };
    let replies = db.pipeline(|p| {
        p.cmd(&[
            b"XADD",
            stream.as_bytes(),
            b"MAXLEN",
            b"1",
            id.as_bytes(),
            b"state",
            value,
        ]);
    })?;
    match replies.as_slice() {
        [Reply::Bulk(stored)] if stored == id.as_bytes() => Ok(()),
        [Reply::Error(_)] if latest(db, key)?.is_some_and(|(v, _)| v >= next) => Err(conflict()),
        _ => Err(io::Error::other("could not commit factor revision")),
    }
}
