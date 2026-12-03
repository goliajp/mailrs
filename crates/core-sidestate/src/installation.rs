//! Host-only V3 installation bootstrap, shared by both mailbox backends.
//! This immutable record identifies the installation and its founding admin.
//! Authentication factors and subsequent role grants have separate lifetimes.
pub mod administrators;
mod alias_review;
pub mod enrollment;
mod factor;
pub mod key_inventory;
pub mod login;
mod override_inventory;
pub mod recovery;
pub mod service_grants;
pub mod services;

use std::io::{self, Read};

use kevy_client::{Connection, Reply};
use serde::{Deserialize, Serialize};

const KEY: &[u8] = b"management:v3:installation";

#[derive(Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Installation {
    pub installation_id: String,
    pub founding_admin_id: String,
    pub founding_username: String,
    pub created_at: i64,
}

pub fn load(db: &mut Connection) -> io::Result<Installation> {
    let data = db
        .get(KEY)?
        .ok_or_else(|| io::Error::new(io::ErrorKind::NotFound, "installation not initialized"))?;
    Ok(serde_json::from_slice(&data)?)
}

pub fn normalize_username(input: &str) -> io::Result<String> {
    let bytes = input.as_bytes();
    if !(1..=64).contains(&bytes.len())
        || !bytes[0].is_ascii_alphabetic()
        || !bytes
            .iter()
            .all(|b| b.is_ascii_alphanumeric() || b"._-".contains(b))
    {
        return Err(io::Error::new(
            io::ErrorKind::InvalidInput,
            "username must start with an ASCII letter and contain 1–64 ASCII letters, digits, dots, underscores or hyphens",
        ));
    }
    Ok(input.to_ascii_lowercase())
}

fn new_id() -> io::Result<String> {
    use base64::{Engine, engine::general_purpose::URL_SAFE_NO_PAD};
    let mut bytes = [0u8; 16];
    getrandom::fill(&mut bytes).map_err(|_| io::Error::other("system randomness unavailable"))?;
    Ok(URL_SAFE_NO_PAD.encode(bytes))
}

/// A concurrent or repeated bootstrap for the same name returns the same IDs.
/// A different name cannot replace the founding principal.
pub fn initialize(db: &mut Connection, name: &str) -> io::Result<Installation> {
    let name = normalize_username(name)?;
    let candidate = Installation {
        installation_id: new_id()?,
        founding_admin_id: new_id()?,
        founding_username: name.clone(),
        created_at: chrono::Utc::now().timestamp(),
    };
    let data = serde_json::to_vec(&candidate)?;
    let reply = db.pipeline(|commands| {
        commands.cmd(&[b"SET", KEY, &data, b"NX"]);
    })?;
    match reply.as_slice() {
        [Reply::Simple(ok)] if ok == b"OK" => Ok(candidate),
        [Reply::Nil] => {
            let data = db
                .get(KEY)?
                .ok_or_else(|| io::Error::other("installation record disappeared"))?;
            let existing: Installation = serde_json::from_slice(&data)?;
            if existing.founding_username == name {
                Ok(existing)
            } else {
                Err(io::Error::new(
                    io::ErrorKind::AlreadyExists,
                    "installation already initialized for a different administrator",
                ))
            }
        }
        _ => Err(io::Error::other("installation store rejected bootstrap")),
    }
}

/// Compare a management field and publish the audit row and field edit in
/// a single store script. A missing audit list is initialized by LPUSH. A list
/// of the wrong type rejects the edit before any directory change.
pub(super) fn change_audited_field(
    db: &mut Connection,
    key: &[u8],
    name: &str,
    previous: Option<&[u8]>,
    replacement: Option<&[u8]>,
    fact: &[u8],
) -> io::Result<bool> {
    change_guarded_field(db, key, name, previous, replacement, fact, None)
}

/// Check a second co-located directory field in the same commit. Service
/// consents use this to require the registration to still be active.
fn change_guarded_field(
    db: &mut Connection,
    key: &[u8],
    name: &str,
    previous: Option<&[u8]>,
    replacement: Option<&[u8]>,
    fact: &[u8],
    guard: Option<(&[u8], &[u8], &[u8])>,
) -> io::Result<bool> {
    use crate::{families::audit::CAP, keys::admin::AUDIT_LOG};
    // Preserve the distinction between a missing field and a corrupt empty value.
    const CHANGE: &[u8] = br#"
if ARGV[8] ~= '' and redis.call('HGET', KEYS[3], ARGV[8]) ~= ARGV[9] then return 0 end
local current = redis.call('HGET', KEYS[1], ARGV[1])
if ARGV[7] == 'absent' then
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
    let (guard_key, guard_field, guard_value) = guard.unwrap_or((key, b"", b""));
    let replies = db.pipeline(|p| {
        p.cmd(&[
            b"EVAL",
            CHANGE,
            b"3",
            key,
            AUDIT_LOG,
            guard_key,
            name.as_bytes(),
            previous.unwrap_or_default(),
            replacement.unwrap_or_default(),
            fact,
            (CAP + CAP / 10).to_string().as_bytes(),
            (CAP - 1).to_string().as_bytes(),
            if previous.is_none() {
                b"absent"
            } else {
                b"present"
            },
            guard_field,
            guard_value,
        ]);
    })?;
    match replies.as_slice() {
        [Reply::Int(0)] => Ok(false),
        [Reply::Int(1)] => Ok(true),
        _ => Err(io::Error::other(
            "could not commit audited management change",
        )),
    }
}

/// Publish an account policy and its management audit fact on one shard.
pub fn set_protocol_policy(
    db: &mut Connection,
    admin: &administrators::Administrator,
    address: &str,
    policy: mailrs_auth_guard::app_passwords::Policy,
) -> io::Result<bool> {
    use mailrs_auth_guard::app_passwords::POLICIES;
    let before = db.hget(POLICIES, address.as_bytes())?;
    let fact = crate::families::audit::prepare(
        db,
        &admin.id,
        "app_password.policy",
        address,
        policy.as_str(),
        chrono::Utc::now().timestamp(),
    )?;
    change_audited_field(
        db,
        POLICIES,
        address,
        before.as_deref(),
        Some(policy.as_str().as_bytes()),
        &fact,
    )
}

fn store() -> io::Result<Connection> {
    let url = std::env::var("MAILRS_KEVY_URL")
        .map_err(|_| io::Error::other("MAILRS_KEVY_URL is required"))?;
    Connection::connect(&url).map_err(|_| io::Error::other("installation store unavailable"))
}

/// Usage shared by the two host bootstrap executables.
pub const HOST_USAGE: &str = "Usage: mailrs-bootstrap-admin COMMAND [ARGS]
  installation-status | init USERNAME | add-instance-admin USERNAME
  enroll USERNAME | recover USERNAME | revoke-sessions USERNAME
  retire-instance-admin USERNAME ID | after-restore
  kit-status | kit-activate | kit-redeem | kit-handoff-status | kit-handoff-stage
  inventory-agent-keys | inventory-web-overrides | review-legacy-aliases
  MAILBOX_ADDRESS    Grant legacy mailbox super permissions";

/// Commands that use only shared installation state, on either mailbox backend.
/// Returning None leaves the caller to handle its legacy mailbox command.
pub fn host_command(args: &[String]) -> Option<std::process::ExitCode> {
    Some(match args {
        [cmd] if cmd == "--help" || cmd == "-h" => {
            println!("{HOST_USAGE}");
            std::process::ExitCode::SUCCESS
        }
        [cmd] if cmd == "installation-status" => host_status(),
        [cmd]
            if matches!(
                cmd.as_str(),
                "kit-status"
                    | "kit-activate"
                    | "kit-redeem"
                    | "kit-handoff-status"
                    | "kit-handoff-stage"
            ) =>
        {
            recovery::host(cmd)
        }
        [cmd] if cmd == "after-restore" => login::host_after_restore(),
        [cmd] if cmd == "review-legacy-aliases" => alias_review::host(),
        [cmd] if cmd == "inventory-web-overrides" => override_inventory::host(),
        [cmd] if cmd == "inventory-agent-keys" => key_inventory::host_inventory(),
        [cmd, name] if cmd == "init" => host_init(name),
        [cmd, name] if cmd == "enroll" => host_enroll(name),
        [cmd, name] if cmd == "recover" => host_recover(name),
        [cmd, name] if cmd == "add-instance-admin" => administrators::host_create(name),
        [cmd, name] if cmd == "revoke-sessions" => login::host_revoke_sessions(name),
        [cmd, name, id] if cmd == "retire-instance-admin" => administrators::host_retire(name, id),
        _ => return None,
    })
}

fn host_status() -> std::process::ExitCode {
    let result = store().and_then(|mut db| match load(&mut db) {
        Ok(installation) => Ok(Some(installation)),
        Err(error) if error.kind() == io::ErrorKind::NotFound => Ok(None),
        Err(error) => Err(error),
    });
    match result {
        Ok(installation) => {
            println!("{}", serde_json::json!({ "installation": installation }));
            std::process::ExitCode::SUCCESS
        }
        Err(error) => {
            eprintln!("Cannot read installation identity: {error}");
            std::process::ExitCode::FAILURE
        }
    }
}

pub fn host_enroll(name: &str) -> std::process::ExitCode {
    host_grant(name, enrollment::issue)
}

pub fn host_recover(name: &str) -> std::process::ExitCode {
    host_grant(name, enrollment::recover)
}

fn host_grant(
    name: &str,
    issue: fn(&mut Connection, &str, &str) -> io::Result<()>,
) -> std::process::ExitCode {
    let result = (|| {
        let mut input = String::new();
        io::stdin().take(45).read_to_string(&mut input)?;
        issue(
            &mut store()?,
            name,
            input.strip_suffix('\n').unwrap_or(&input),
        )
    })();
    match result {
        Ok(()) => std::process::ExitCode::SUCCESS,
        Err(error) => {
            eprintln!("Enrollment setup failed: {error}");
            std::process::ExitCode::FAILURE
        }
    }
}

pub fn host_init(name: &str) -> std::process::ExitCode {
    let result = (|| {
        normalize_username(name)?;
        initialize(&mut store()?, name)
    })();
    match result {
        Ok(record) => {
            println!(
                "Installation {}. Founding administrator {} ({}).",
                record.installation_id, record.founding_username, record.founding_admin_id
            );
            std::process::ExitCode::SUCCESS
        }
        Err(error) => {
            eprintln!("Installation setup failed: {error}");
            std::process::ExitCode::FAILURE
        }
    }
}
