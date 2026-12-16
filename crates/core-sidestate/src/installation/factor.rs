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
fn latest(db: &mut Connection, stream: &str) -> io::Result<Option<(u64, Vec<u8>)>> {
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
    material(db, key, false)
}

/// Read like [`read`], deleting a pending value so that it is used once.
pub(super) fn take(db: &mut Connection, key: &str) -> io::Result<(u64, Option<Vec<u8>>)> {
    material(db, key, true)
}

fn material(db: &mut Connection, key: &str, take: bool) -> io::Result<(u64, Option<Vec<u8>>)> {
    let revision = match latest(db, &format!("{{admin:audit_log}}:{key}:revision"))? {
        Some(revision) => Some(revision),
        None => latest(db, &format!("{key}:revision"))?,
    };
    let Some((revision, value)) = revision else {
        return Ok((0, db.get(key.as_bytes())?));
    };
    let material = match value.split_first() {
        Some((0, suffix)) => {
            let id = std::str::from_utf8(suffix).map_err(|_| malformed())?;
            let pending = format!("{key}:pending:{id}");
            if take {
                getdel(db, &pending)?
            } else {
                db.get(pending.as_bytes())?
            }
        }
        Some((&super::enrollment::REGISTERED | &super::enrollment::RESTORED_REGISTRATION, _)) => {
            Some(value)
        }
        _ => return Err(malformed()),
    };
    Ok((revision, material))
}

fn getdel(db: &mut Connection, key: &str) -> io::Result<Option<Vec<u8>>> {
    let replies = db.pipeline(|p| {
        p.cmd(&[b"GETDEL", key.as_bytes()]);
    })?;
    match replies.as_slice() {
        [Reply::Bulk(value)] => Ok(Some(value.clone())),
        [Reply::Nil] => Ok(None),
        _ => Err(io::Error::other("could not consume the pending factor")),
    }
}

pub(super) fn pending(
    db: &mut Connection,
    key: &str,
    data: &[u8],
    ttl: Duration,
) -> io::Result<Vec<u8>> {
    let suffix = new_id()?;
    db.set_with_ttl(format!("{key}:pending:{suffix}").as_bytes(), data, ttl)?;
    let mut pointer = vec![0];
    pointer.extend_from_slice(suffix.as_bytes());
    Ok(pointer)
}

pub(super) fn replace(
    db: &mut Connection,
    key: &str,
    revision: u64,
    data: &[u8],
    ttl: Option<Duration>,
    audit: Option<&[u8]>,
) -> io::Result<()> {
    use crate::{families::audit::CAP, keys::admin::AUDIT_LOG};
    let stream = format!("{{admin:audit_log}}:{key}:revision");
    let next = revision.checked_add(1).ok_or_else(malformed)?;
    let id = format!("{next}-0");
    let pointer;
    let value = if let Some(ttl) = ttl {
        pointer = pending(db, key, data, ttl)?;
        &pointer
    } else {
        data
    };
    // LLEN checks the log type before changing the factor. A stale XADD ID
    // stops the script before the caller's audit fact is appended.
    const AUDITED: &[u8] = br#"
redis.call('LLEN', KEYS[2])
local stored = redis.call('XADD', KEYS[1], 'MAXLEN', 1, ARGV[1], 'state', ARGV[2])
local length = redis.call('LPUSH', KEYS[2], ARGV[3])
if length > tonumber(ARGV[4]) then redis.call('LTRIM', KEYS[2], 0, ARGV[5]) end
return stored
"#;
    let replies = db.pipeline(|p| {
        if let Some(row) = audit {
            p.cmd(&[
                b"EVAL",
                AUDITED,
                b"2",
                stream.as_bytes(),
                AUDIT_LOG,
                id.as_bytes(),
                value,
                row,
                (CAP + CAP / 10).to_string().as_bytes(),
                (CAP - 1).to_string().as_bytes(),
            ]);
        } else {
            p.cmd(&[
                b"XADD",
                stream.as_bytes(),
                b"MAXLEN",
                b"1",
                id.as_bytes(),
                b"state",
                value,
            ]);
        }
    })?;
    match replies.as_slice() {
        [Reply::Bulk(stored)] if stored == id.as_bytes() => Ok(()),
        [Reply::Error(_)] if latest(db, &stream)?.is_some_and(|(v, _)| v >= next) => {
            Err(conflict())
        }
        _ => Err(io::Error::other("could not commit factor revision")),
    }
}

/// Publish a verified passkey only while the installation still accepts the
/// ceremony. The epoch and stream share the audit hash slot.
pub(super) fn register(
    db: &mut Connection,
    key: &str,
    revision: u64,
    data: &[u8],
    installation: &str,
    epoch: Option<&str>,
    audit: Option<&[u8]>,
) -> io::Result<()> {
    use crate::{families::audit::CAP, keys::admin::AUDIT_LOG};
    let stream = format!("{{admin:audit_log}}:{key}:revision");
    let next = revision.checked_add(1).ok_or_else(malformed)?;
    let id = format!("{next}-0");
    let authority = super::login::authority_key(installation);
    const COMMIT: &[u8] = br#"
local epoch = redis.call('HGET', KEYS[2], 'session-epoch') or ''
if epoch ~= ARGV[1] then return 0 end
if ARGV[4] ~= '' then redis.call('LLEN', KEYS[3]) end
local stored = redis.call('XADD', KEYS[1], 'MAXLEN', 1, ARGV[2], 'state', ARGV[3])
if ARGV[4] ~= '' then
    local length = redis.call('LPUSH', KEYS[3], ARGV[4])
    if length > tonumber(ARGV[5]) then redis.call('LTRIM', KEYS[3], 0, ARGV[6]) end
end
return stored
"#;
    let result = db.pipeline(|p| {
        p.cmd(&[
            b"EVAL",
            COMMIT,
            b"3",
            stream.as_bytes(),
            authority.as_bytes(),
            AUDIT_LOG,
            epoch.unwrap_or_default().as_bytes(),
            id.as_bytes(),
            data,
            audit.unwrap_or_default(),
            (CAP + CAP / 10).to_string().as_bytes(),
            (CAP - 1).to_string().as_bytes(),
        ]);
    })?;
    match result.as_slice() {
        [Reply::Bulk(found)] if found == id.as_bytes() => Ok(()),
        [Reply::Int(0)] => Err(conflict()),
        [Reply::Error(_)] if latest(db, &stream)?.is_some_and(|(v, _)| v >= next) => {
            Err(conflict())
        }
        _ => Err(io::Error::other("could not register factor")),
    }
}
