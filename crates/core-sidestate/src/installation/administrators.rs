//! Instance administrators provisioned by the installation host. Each has
//! its own factor slot. The original installation record supplies the founder.
use super::{Installation, load, new_id, username};
use kevy_client::{Connection, Reply};
use serde::Serialize;
use std::io;

#[derive(Debug, Serialize)]
pub struct Administrator {
    pub installation_id: String,
    pub id: String,
    pub username: String,
}

impl From<Installation> for Administrator {
    fn from(record: Installation) -> Self {
        Self {
            installation_id: record.installation_id,
            id: record.founding_admin_id,
            username: record.founding_username,
        }
    }
}

fn directory(installation: &Installation) -> String {
    format!(
        "management:v3:administrators:{}",
        installation.installation_id
    )
}

pub fn lookup(db: &mut Connection, name: &str) -> io::Result<Administrator> {
    let record = load(db)?;
    let name = username(name)?;
    if name == record.founding_username {
        return Ok(record.into());
    }
    let raw = db
        .hget(directory(&record).as_bytes(), name.as_bytes())?
        .ok_or_else(|| io::Error::new(io::ErrorKind::NotFound, "unknown administrator"))?;
    let id =
        String::from_utf8(raw).map_err(|err| io::Error::new(io::ErrorKind::InvalidData, err))?;
    Ok(Administrator {
        installation_id: record.installation_id,
        username: name,
        id,
    })
}

/// A single directory read produces the named accounts for this installation.
pub fn list(db: &mut Connection) -> io::Result<Vec<Administrator>> {
    let installation = load(db)?;
    let entries = db.hgetall(directory(&installation).as_bytes())?;
    let mut rows = Vec::with_capacity(entries.len() / 2 + 1);
    let fields = entries.chunks_exact(2);
    if !fields.remainder().is_empty() {
        return Err(io::Error::new(
            io::ErrorKind::InvalidData,
            "incomplete administrator directory",
        ));
    }
    for item in fields {
        let decode = |bytes: &[u8]| {
            std::str::from_utf8(bytes)
                .map(str::to_owned)
                .map_err(|error| io::Error::new(io::ErrorKind::InvalidData, error))
        };
        rows.push(Administrator {
            installation_id: installation.installation_id.clone(),
            username: decode(&item[0])?,
            id: decode(&item[1])?,
        });
    }
    rows.push(installation.into());
    rows.sort_unstable_by(|a, b| a.username.cmp(&b.username));
    Ok(rows)
}

/// An explicit host command creates an instance administrator. Retrying
/// after a lost response returns the same principal, preserving its factors.
pub fn create(db: &mut Connection, name: &str) -> io::Result<Administrator> {
    let name = username(name)?;
    let record = load(db)?;
    if name == record.founding_username {
        return Ok(record.into());
    }
    let key = directory(&record);
    let id = new_id()?;
    let replies = db.pipeline(|p| {
        p.cmd(&[b"HSETNX", key.as_bytes(), name.as_bytes(), id.as_bytes()]);
    })?;
    match replies.as_slice() {
        [Reply::Int(1)] => {
            crate::families::audit::append(
                db,
                "installation-owner",
                "management.administrator.create",
                &id,
                "instance administrator",
                chrono::Utc::now().timestamp(),
            )?;
            Ok(Administrator {
                installation_id: record.installation_id,
                username: name,
                id,
            })
        }
        [Reply::Int(0)] => lookup(db, &name),
        _ => Err(io::Error::other("could not register administrator")),
    }
}

/// Retire precisely the identity the operator reviewed. Reusing a username
/// for a new principal cannot make an old removal request apply to it.
pub fn retire(db: &mut Connection, name: &str, id: &str) -> io::Result<()> {
    let name = username(name)?;
    let installation = load(db)?;
    if name == installation.founding_username {
        return Err(io::Error::new(
            io::ErrorKind::PermissionDenied,
            "transfer installation ownership before retiring the founder",
        ));
    }
    let key = directory(&installation);
    const REMOVE: &[u8] = br#"
if redis.call('HGET', KEYS[1], ARGV[1]) ~= ARGV[2] then return 0 end
return redis.call('HDEL', KEYS[1], ARGV[1])
"#;
    let result = db.pipeline(|p| {
        p.cmd(&[
            b"EVAL",
            REMOVE,
            b"1",
            key.as_bytes(),
            name.as_bytes(),
            id.as_bytes(),
        ]);
    })?;
    match result.as_slice() {
        [Reply::Int(1)] => crate::families::audit::append(
            db,
            "installation-owner",
            "management.administrator.retire",
            id,
            "instance administrator",
            chrono::Utc::now().timestamp(),
        ),
        [Reply::Int(0)] => Err(io::Error::new(
            io::ErrorKind::NotFound,
            "administrator name and ID no longer match the directory",
        )),
        _ => Err(io::Error::other("could not retire administrator")),
    }
}

pub fn host_retire(name: &str, id: &str) -> std::process::ExitCode {
    match super::store().and_then(|mut db| retire(&mut db, name, id)) {
        Ok(()) => {
            println!("Retired administrator {name} ({id}).");
            std::process::ExitCode::SUCCESS
        }
        Err(error) => {
            eprintln!("Could not retire administrator: {error}");
            std::process::ExitCode::FAILURE
        }
    }
}

pub fn host_create(name: &str) -> std::process::ExitCode {
    match super::store().and_then(|mut db| create(&mut db, name)) {
        Ok(admin) => {
            println!("Instance administrator {} ({}).", admin.username, admin.id);
            std::process::ExitCode::SUCCESS
        }
        Err(error) => {
            eprintln!("Could not provision administrator: {error}");
            std::process::ExitCode::FAILURE
        }
    }
}
