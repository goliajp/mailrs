//! Instance administrators provisioned by the installation host. Each has
//! its own factor slot. The immutable installation record seeds the first directory entry.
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

const OWNER: &[u8] = b"owner";

#[derive(Serialize, Deserialize)]
struct Ownership {
    username: String,
    id: String,
    revision: u64,
}

/// Retain the exact bytes for transactions which must reject a concurrent handoff.
pub(super) struct Owner {
    pub admin: Administrator,
    pub revision: u64,
    pub raw: Vec<u8>,
}

pub(super) fn owner(db: &mut Connection, installation: &Installation) -> io::Result<Owner> {
    let authority = super::login::authority_key(&installation.installation_id);
    let raw = match db.hget(authority.as_bytes(), OWNER)? {
        Some(raw) => raw,
        None => {
            let initial = serde_json::to_vec(&Ownership {
                username: installation.founding_username.clone(),
                id: installation.founding_admin_id.clone(),
                revision: 0,
            })?;
            let initialized = db.pipeline(|p| {
                p.cmd(&[b"HSETNX", authority.as_bytes(), OWNER, &initial]);
            })?;
            if !matches!(initialized.as_slice(), [Reply::Int(0 | 1)]) {
                return Err(io::Error::other(
                    "could not initialize installation ownership",
                ));
            }
            db.hget(authority.as_bytes(), OWNER)?
                .ok_or_else(|| io::Error::other("installation ownership missing"))?
        }
    };
    let binding: Ownership = serde_json::from_slice(&raw)?;
    let admin = lookup(db, &binding.username)?;
    if admin.id != binding.id || admin.scope != ManagementScope::Instance {
        return Err(io::Error::other(
            "installation owner does not match administrator directory",
        ));
    }
    Ok(Owner {
        admin,
        revision: binding.revision,
        raw,
    })
}

impl Owner {
    pub(super) fn successor(&self, admin: &Administrator) -> io::Result<Vec<u8>> {
        Ok(serde_json::to_vec(&Ownership {
            username: admin.username.clone(),
            id: admin.id.clone(),
            revision: self
                .revision
                .checked_add(1)
                .ok_or_else(|| io::Error::other("ownership revision exhausted"))?,
        })?)
    }
}

pub(super) fn instance_snapshot(
    db: &mut Connection,
    installation: &Installation,
    admin: &Administrator,
) -> io::Result<(String, Vec<u8>)> {
    let key = directory(db, installation)?;
    let raw = db
        .hget(key.as_bytes(), admin.username.as_bytes())?
        .ok_or_else(|| io::Error::new(io::ErrorKind::NotFound, "administrator retired"))?;
    let binding = Binding::read(&raw)?;
    if binding.id != admin.id || binding.scope != ManagementScope::Instance {
        return Err(io::Error::new(
            io::ErrorKind::PermissionDenied,
            "instance administrator changed",
        ));
    }
    Ok((key, raw))
}

pub fn current_owner(db: &mut Connection) -> io::Result<Administrator> {
    let installation = load(db)?;
    Ok(owner(db, &installation)?.admin)
}

const IMPORTED: &[u8] = b":imported";
const FOUNDER_IMPORTED: &[u8] = b":founder-imported";

/// The directory and the audit list must share a store shard for one Lua edit.
/// Import the early V3 layout once. The marker is published in the same script
/// as the copy so concurrent readers never observe an incomplete directory.
pub(super) fn directory(db: &mut Connection, installation: &Installation) -> io::Result<String> {
    let old = format!(
        "management:v3:administrators:{}",
        installation.installation_id
    );
    let key = format!("{{admin:audit_log}}:{old}");
    if db.hget(key.as_bytes(), FOUNDER_IMPORTED)?.is_some() {
        return Ok(key);
    }
    let entries = if db.hget(key.as_bytes(), IMPORTED)?.is_some() {
        Vec::new()
    } else {
        db.hgetall(old.as_bytes())?
    };
    for pair in entries.chunks_exact(2) {
        let username = std::str::from_utf8(&pair[0]).map_err(io::Error::other)?;
        if normalize_username(username)? != username || username == installation.founding_username {
            return Err(io::Error::other("invalid legacy administrator name"));
        }
        Binding::read(&pair[1])?;
    }
    const IMPORT: &[u8] = br#"
if redis.call('HEXISTS', KEYS[1], ARGV[2]) == 1 then return 1 end
if redis.call('HEXISTS', KEYS[1], ARGV[3]) == 1 then return 0 end
if redis.call('HEXISTS', KEYS[1], ARGV[1]) == 0 then
    for i = 5, #ARGV, 2 do redis.call('HSET', KEYS[1], ARGV[i], ARGV[i+1]) end
end
redis.call('HSET', KEYS[1], ARGV[3], ARGV[4], ARGV[1], '1', ARGV[2], '1')
return 1
"#;
    let mut args: Vec<&[u8]> = vec![
        b"EVAL",
        IMPORT,
        b"1",
        key.as_bytes(),
        IMPORTED,
        FOUNDER_IMPORTED,
        installation.founding_username.as_bytes(),
        installation.founding_admin_id.as_bytes(),
    ];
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
        if item[0] == IMPORTED || item[0] == FOUNDER_IMPORTED {
            continue;
        }
        let name = std::str::from_utf8(&item[0])
            .map_err(|e| io::Error::new(io::ErrorKind::InvalidData, e))?;
        rows.push(
            Binding::read(&item[1])?
                .administrator(installation.installation_id.clone(), name.to_owned()),
        );
    }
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
    if super::change_audited_field(db, key.as_bytes(), &name, None, Some(&raw), &fact)? {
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
    if super::change_audited_field(db, key.as_bytes(), &name, Some(&raw), Some(&updated), &fact)? {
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
    let owner = owner(db, &installation)?;
    if id == owner.admin.id {
        return Err(io::Error::new(
            io::ErrorKind::PermissionDenied,
            "transfer installation ownership before retiring its owner",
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
    let authority = super::login::authority_key(&installation.installation_id);
    if super::change_guarded_field(
        db,
        key.as_bytes(),
        &name,
        Some(&raw),
        None,
        &fact,
        Some((authority.as_bytes(), OWNER, &owner.raw)),
    )? {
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
