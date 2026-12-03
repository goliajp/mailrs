//! Instance administrators provisioned by the installation host. Each has
//! its own factor slot. The original installation record supplies the founder.
use super::{Installation, load, new_id, normalize_username};
use base64::{Engine, engine::general_purpose::URL_SAFE_NO_PAD};
use kevy_client::{Connection, Reply};
use mailrs_core_api::management::ManagementScope;
use serde::{Deserialize, Serialize};
use std::io;

#[derive(Clone, Debug, Serialize)]
pub struct Administrator {
    pub installation_id: String,
    pub id: String,
    pub username: String,
    pub scope: ManagementScope,
    pub revision: u64,
}

impl From<Installation> for Administrator {
    fn from(record: Installation) -> Self {
        Self {
            installation_id: record.installation_id,
            id: record.founding_admin_id,
            username: record.founding_username,
            scope: ManagementScope::Instance,
            revision: 0,
        }
    }
}

const IMPORTED: &[u8] = b":imported";

/// The directory and the audit list must share a store shard for one Lua edit.
/// Import the early V3 layout once. The marker is published in the same script
/// as the copy so concurrent readers never observe an incomplete directory.
fn directory(db: &mut Connection, installation: &Installation) -> io::Result<String> {
    let old = format!(
        "management:v3:administrators:{}",
        installation.installation_id
    );
    let key = format!("{{admin:audit_log}}:{old}");
    if db.hget(key.as_bytes(), IMPORTED)?.is_some() {
        return Ok(key);
    }
    let entries = db.hgetall(old.as_bytes())?;
    for pair in entries.chunks_exact(2) {
        let username = std::str::from_utf8(&pair[0]).map_err(io::Error::other)?;
        if normalize_username(username)? != username {
            return Err(io::Error::other("invalid legacy administrator name"));
        }
        Binding::read(&pair[1])?;
    }
    const IMPORT: &[u8] = br#"
if redis.call('HEXISTS', KEYS[1], ARGV[1]) == 1 then return 1 end
for i = 2, #ARGV, 2 do redis.call('HSET', KEYS[1], ARGV[i], ARGV[i+1]) end
redis.call('HSET', KEYS[1], ARGV[1], '1')
return 1
"#;
    let mut args: Vec<&[u8]> = vec![b"EVAL", IMPORT, b"1", key.as_bytes(), IMPORTED];
    args.extend(entries.iter().map(Vec::as_slice));
    let result = db.pipeline(|p| {
        p.cmd(&args);
    })?;
    match result.as_slice() {
        [Reply::Int(1)] => Ok(key),
        _ => Err(io::Error::other(
            "could not initialize audited administrator directory",
        )),
    }
}

#[derive(Deserialize, Serialize)]
struct Binding {
    #[serde(default)]
    revision: u64,
    id: String,
    scope: ManagementScope,
}

impl Binding {
    fn read(raw: &[u8]) -> io::Result<Self> {
        let invalid =
            || io::Error::new(io::ErrorKind::InvalidData, "invalid administrator binding");
        let binding: Self = if raw.starts_with(b"{") {
            serde_json::from_slice(raw)?
        } else {
            // Early independent instance administrators were stored as a bare ID.
            Self {
                id: std::str::from_utf8(raw).map_err(|_| invalid())?.to_owned(),
                scope: ManagementScope::Instance,
                revision: 0,
            }
        };
        if URL_SAFE_NO_PAD
            .decode(&binding.id)
            .map_err(|_| invalid())?
            .len()
            != 16
        {
            return Err(invalid());
        }
        Ok(binding)
    }

    fn administrator(self, installation_id: String, username: String) -> Administrator {
        Administrator {
            installation_id,
            username,
            id: self.id,
            scope: self.scope,
            revision: self.revision,
        }
    }
}

pub fn lookup(db: &mut Connection, name: &str) -> io::Result<Administrator> {
    let record = load(db)?;
    let name = normalize_username(name)?;
    if name == record.founding_username {
        return Ok(record.into());
    }
    let key = directory(db, &record)?;
    let raw = db
        .hget(key.as_bytes(), name.as_bytes())?
        .ok_or_else(|| io::Error::new(io::ErrorKind::NotFound, "unknown administrator"))?;
    Ok(Binding::read(&raw)?.administrator(record.installation_id, name))
}

/// A single directory read produces the named accounts for this installation.
pub fn list(db: &mut Connection) -> io::Result<Vec<Administrator>> {
    let installation = load(db)?;
    let key = directory(db, &installation)?;
    let entries = db.hgetall(key.as_bytes())?;
    let mut rows = Vec::with_capacity(entries.len() / 2 + 1);
    let fields = entries.chunks_exact(2);
    if !fields.remainder().is_empty() {
        return Err(io::Error::new(
            io::ErrorKind::InvalidData,
            "incomplete administrator directory",
        ));
    }
    for item in fields {
        if item[0] == IMPORTED {
            continue;
        }
        let name = std::str::from_utf8(&item[0])
            .map_err(|e| io::Error::new(io::ErrorKind::InvalidData, e))?;
        rows.push(
            Binding::read(&item[1])?
                .administrator(installation.installation_id.clone(), name.to_owned()),
        );
    }
    rows.push(installation.into());
    rows.sort_unstable_by(|a, b| a.username.cmp(&b.username));
    Ok(rows)
}

/// An explicit host command creates an instance administrator. Retrying
/// after a lost response returns the same principal, preserving its factors.
pub fn create(db: &mut Connection, name: &str) -> io::Result<Administrator> {
    create_scoped(
        db,
        name,
        ManagementScope::Instance,
        "installation-owner",
        None,
    )
}

pub fn create_delegated(
    db: &mut Connection,
    name: &str,
    domains: std::collections::BTreeSet<String>,
    actor: &str,
    grant: &str,
) -> io::Result<Administrator> {
    if domains.is_empty() {
        return Err(io::Error::new(
            io::ErrorKind::InvalidInput,
            "select at least one hosted domain",
        ));
    }
    create_scoped(
        db,
        name,
        ManagementScope::Domains { domains },
        actor,
        Some(grant),
    )
}

/// Compare the reviewed binding and publish the audit row and directory edit in
/// a single store script. A missing audit list is initialized by LPUSH. A list
/// of the wrong type rejects the edit before any directory change.
fn change_directory(
    db: &mut Connection,
    key: &str,
    name: &str,
    previous: Option<&[u8]>,
    replacement: Option<&[u8]>,
    fact: &[u8],
) -> io::Result<bool> {
    use crate::{families::audit::CAP, keys::admin::AUDIT_LOG};
    // Valid directory records are never empty. Redis returns false for an
    // absent hash field, distinct from a stored empty string.
    const CHANGE: &[u8] = br#"
local current = redis.call('HGET', KEYS[1], ARGV[1])
if ARGV[2] == '' then
    if current then return 0 end
elseif current ~= ARGV[2] then return 0 end
local length = redis.call('LPUSH', KEYS[2], ARGV[4])
if length > tonumber(ARGV[5]) then redis.call('LTRIM', KEYS[2], 0, ARGV[6]) end
if ARGV[3] == '' then
    redis.call('HDEL', KEYS[1], ARGV[1])
else
    redis.call('HSET', KEYS[1], ARGV[1], ARGV[3])
end
return 1
"#;
    let replies = db.pipeline(|p| {
        p.cmd(&[
            b"EVAL",
            CHANGE,
            b"2",
            key.as_bytes(),
            AUDIT_LOG,
            name.as_bytes(),
            previous.unwrap_or_default(),
            replacement.unwrap_or_default(),
            fact,
            (CAP + CAP / 10).to_string().as_bytes(),
            (CAP - 1).to_string().as_bytes(),
        ]);
    })?;
    match replies.as_slice() {
        [Reply::Int(0)] => Ok(false),
        [Reply::Int(1)] => Ok(true),
        _ => Err(io::Error::other(
            "could not commit audited administrator change",
        )),
    }
}

fn create_scoped(
    db: &mut Connection,
    name: &str,
    scope: ManagementScope,
    actor: &str,
    grant: Option<&str>,
) -> io::Result<Administrator> {
    let existing = |admin: Administrator| {
        if grant.is_none() && admin.scope == scope {
            Ok(admin)
        } else {
            Err(io::Error::new(
                io::ErrorKind::AlreadyExists,
                "administrator username already in use",
            ))
        }
    };
    let name = normalize_username(name)?;
    let record = load(db)?;
    if name == record.founding_username {
        return existing(record.into());
    }
    let key = directory(db, &record)?;
    if let Some(raw) = db.hget(key.as_bytes(), name.as_bytes())? {
        return existing(Binding::read(&raw)?.administrator(record.installation_id, name));
    }
    let binding = Binding {
        id: new_id()?,
        revision: 1,
        scope: scope.clone(),
    };
    let raw = serde_json::to_vec(&binding)?;
    let admin = binding.administrator(record.installation_id, name.clone());
    if let Some(grant) = grant {
        super::enrollment::prime(db, &admin, grant)?;
    }
    let fact = crate::families::audit::prepare(
        db,
        actor,
        "management.administrator.create",
        &admin.id,
        &serde_json::to_string(&scope)?,
        chrono::Utc::now().timestamp(),
    )?;
    if change_directory(db, &key, &name, None, Some(&raw), &fact)? {
        Ok(admin)
    } else {
        existing(lookup(db, &name)?)
    }
}

/// Replace only the delegation revision reviewed by the caller.
pub fn set_domains(
    db: &mut Connection,
    name: &str,
    id: &str,
    revision: u64,
    domains: std::collections::BTreeSet<String>,
    actor: &str,
) -> io::Result<Administrator> {
    let name = normalize_username(name)?;
    let installation = load(db)?;
    let key = directory(db, &installation)?;
    let conflict = || {
        io::Error::new(
            io::ErrorKind::AlreadyExists,
            "administrator delegation changed",
        )
    };
    let raw = db
        .hget(key.as_bytes(), name.as_bytes())?
        .ok_or_else(conflict)?;
    let mut binding = Binding::read(&raw)?;
    if binding.id != id
        || binding.revision != revision
        || binding.scope == ManagementScope::Instance
    {
        return Err(conflict());
    }
    let before = binding.scope;
    binding.scope = ManagementScope::Domains { domains };
    binding.revision = revision
        .checked_add(1)
        .ok_or_else(|| io::Error::other("administrator revision exhausted"))?;
    let updated = serde_json::to_vec(&binding)?;
    let detail =
        serde_json::json!({"before":before,"after":binding.scope,"revision":binding.revision});
    let fact = crate::families::audit::prepare(
        db,
        actor,
        "management.administrator.domains",
        id,
        &detail.to_string(),
        chrono::Utc::now().timestamp(),
    )?;
    if change_directory(db, &key, &name, Some(&raw), Some(&updated), &fact)? {
        Ok(binding.administrator(installation.installation_id, name))
    } else {
        Err(conflict())
    }
}

/// Retire precisely the identity the operator reviewed. Reusing a username
/// for a new principal cannot make an old removal request apply to it.
pub fn retire(db: &mut Connection, name: &str, id: &str) -> io::Result<()> {
    let name = normalize_username(name)?;
    let installation = load(db)?;
    if name == installation.founding_username {
        return Err(io::Error::new(
            io::ErrorKind::PermissionDenied,
            "transfer installation ownership before retiring the founder",
        ));
    }
    let key = directory(db, &installation)?;
    let missing = || {
        io::Error::new(
            io::ErrorKind::NotFound,
            "administrator name and ID no longer match the directory",
        )
    };
    let raw = db
        .hget(key.as_bytes(), name.as_bytes())?
        .ok_or_else(missing)?;
    if Binding::read(&raw)?.id != id {
        return Err(missing());
    }
    let fact = crate::families::audit::prepare(
        db,
        "installation-owner",
        "management.administrator.retire",
        id,
        &name,
        chrono::Utc::now().timestamp(),
    )?;
    if change_directory(db, &key, &name, Some(&raw), None, &fact)? {
        Ok(())
    } else {
        Err(missing())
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
