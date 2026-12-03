//! Host-only V3 installation bootstrap, shared by both mailbox backends.
//! This immutable record identifies the installation and its founding admin.
//! Authentication factors and subsequent role grants have separate lifetimes.
pub mod administrators;
pub mod enrollment;
mod factor;
pub mod key_inventory;
pub mod login;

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

fn store() -> io::Result<Connection> {
    let url = std::env::var("MAILRS_KEVY_URL")
        .map_err(|_| io::Error::other("MAILRS_KEVY_URL is required"))?;
    Connection::connect(&url).map_err(|_| io::Error::other("installation store unavailable"))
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
