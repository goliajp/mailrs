//! Host-only recovery for the founding administrator. Only proof digests enter
//! persistent installation state. The ciphertext belongs to the custodian.
use std::{collections::BTreeSet, io, time::Duration};

use kevy_client::{Connection, Reply};
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};

use super::{enrollment, factor, load, login, new_id};
use crate::{families::audit, keys::admin::AUDIT_LOG};

#[derive(Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub struct Activation {
    pub installation: String,
    pub founder: String,
    pub previous_epoch: Option<String>,
    pub generation: String,
    pub custodian: String,
    pub proofs: BTreeSet<String>,
}

#[derive(Deserialize, Serialize)]
struct ActiveKit {
    epoch: String,
    generation: String,
    custodian: String,
    proofs: BTreeSet<String>,
}

fn denied() -> io::Error {
    io::Error::new(
        io::ErrorKind::PermissionDenied,
        "recovery kit is invalid or changed",
    )
}

fn read(db: &mut Connection, key: &str) -> io::Result<Option<(Vec<u8>, ActiveKit)>> {
    db.hget(key.as_bytes(), b"recovery-kit")?
        .map(|bytes| {
            let kit = serde_json::from_slice(&bytes)?;
            Ok((bytes, kit))
        })
        .transpose()
}

pub fn status(db: &mut Connection) -> io::Result<serde_json::Value> {
    let owner = load(db)?;
    let epoch = login::session_epoch(db, &owner.installation_id)?;
    let current = read(db, &login::authority_key(&owner.installation_id))?
        .map(|(_, kit)| kit)
        .filter(|kit| Some(&kit.epoch) == epoch.as_ref());
    Ok(serde_json::json!({
        "installation": owner.installation_id, "founder": owner.founding_admin_id,
        "username": owner.founding_username, "epoch": epoch,
        "generation": current.as_ref().map(|k| &k.generation),
        "custodian": current.as_ref().map(|k| &k.custodian),
        "remaining": current.map_or(0, |k| k.proofs.len())
    }))
}

fn hex_field(s: &str, len: usize) -> bool {
    s.len() == len
        && s.bytes()
            .all(|v| v.is_ascii_digit() || (b'a'..=b'f').contains(&v))
}

pub fn activate(db: &mut Connection, input: Activation) -> io::Result<()> {
    let owner = load(db)?;
    if input.installation != owner.installation_id
        || input.founder != owner.founding_admin_id
        || !hex_field(&input.generation, 32)
        || !hex_field(&input.custodian, 64)
        || input.proofs.len() != 8
        || !input.proofs.iter().all(|v| hex_field(v, 64))
    {
        return Err(denied());
    }
    let key = login::authority_key(&owner.installation_id);
    let epoch = new_id()?;
    let detail = format!(
        "generation={} custodian={}",
        input.generation, input.custodian
    );
    let kit = ActiveKit {
        epoch: epoch.clone(),
        generation: input.generation,
        custodian: input.custodian,
        proofs: input.proofs,
    };
    let row = audit::prepare(
        db,
        "installation-owner",
        "management.recovery.activate",
        &owner.founding_admin_id,
        &detail,
        chrono::Utc::now().timestamp(),
    )?;
    const ACTIVATE: &[u8] = br#"
if (redis.call('HGET', KEYS[1], 'session-epoch') or '') ~= ARGV[1] then return 0 end
local len = redis.call('LPUSH', KEYS[2], ARGV[4])
redis.call('HSET', KEYS[1], 'session-epoch', ARGV[2], 'recovery-kit', ARGV[3])
if len > tonumber(ARGV[5]) then redis.call('LTRIM', KEYS[2], 0, ARGV[6]) end
return 1"#;
    let encoded = serde_json::to_vec(&kit)?;
    let replies = db.pipeline(|p| {
        p.cmd(&[
            b"EVAL",
            ACTIVATE,
            b"2",
            key.as_bytes(),
            AUDIT_LOG,
            input
                .previous_epoch
                .as_deref()
                .unwrap_or_default()
                .as_bytes(),
            epoch.as_bytes(),
            &encoded,
            &row,
            (audit::CAP + audit::CAP / 10).to_string().as_bytes(),
            (audit::CAP - 1).to_string().as_bytes(),
        ]);
    })?;
    committed(&replies)
}

fn committed(replies: &[Reply]) -> io::Result<()> {
    match replies {
        [Reply::Int(1)] => Ok(()),
        [Reply::Int(0)] => Err(denied()),
        _ => Err(io::Error::other("could not commit installation recovery")),
    }
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Redemption {
    pub generation: String,
    pub code: String,
    pub enrollment_grant: String,
}

pub fn redeem(db: &mut Connection, request: Redemption) -> io::Result<()> {
    let owner = load(db)?;
    let key = login::authority_key(&owner.installation_id);
    let (stored, mut kit) = read(db, &key)?.ok_or_else(denied)?;
    if kit.generation != request.generation
        || !hex_field(&request.code, 64)
        || !kit.proofs.remove(
            &Sha256::digest(request.code.as_bytes())
                .iter()
                .map(|b| format!("{b:02x}"))
                .collect::<String>(),
        )
    {
        return Err(denied());
    }
    let admin = super::administrators::Administrator::from(owner);
    let slot = enrollment::factor_key(&admin);
    let (revision, _) = factor::read(db, &slot)?;
    let revision = revision.checked_add(1).ok_or_else(denied)?;
    let grant = enrollment::grant_material(&request.enrollment_grant, Some(&kit.epoch))?;
    let pointer = factor::pending(db, &slot, &grant, Duration::from_secs(600))?;
    let fact = audit::prepare(
        db,
        "installation-owner",
        "management.recovery.redeem",
        &admin.id,
        &format!("generation={}", kit.generation),
        chrono::Utc::now().timestamp(),
    )?;
    // All three keys share one shard. A changed generation, consumed code,
    // superseded factor or unusable audit list rejects the transition.
    const REDEEM: &[u8] = br#"
if redis.call('HGET', KEYS[1], 'session-epoch') ~= ARGV[1]
    or redis.call('HGET', KEYS[1], 'recovery-kit') ~= ARGV[2] then return 0 end
redis.call('LLEN', KEYS[3])
redis.call('XADD', KEYS[2], 'MAXLEN', 1, ARGV[3], 'state', ARGV[4])
redis.call('HSET', KEYS[1], 'recovery-kit', ARGV[5])
local len = redis.call('LPUSH', KEYS[3], ARGV[6])
if len > tonumber(ARGV[7]) then redis.call('LTRIM', KEYS[3], 0, ARGV[8]) end
return 1"#;
    let updated = serde_json::to_vec(&kit)?;
    let replies = db.pipeline(|p| {
        p.cmd(&[
            b"EVAL",
            REDEEM,
            b"3",
            key.as_bytes(),
            format!("{{admin:audit_log}}:{slot}:revision").as_bytes(),
            AUDIT_LOG,
            kit.epoch.as_bytes(),
            &stored,
            format!("{revision}-0").as_bytes(),
            &pointer,
            &updated,
            &fact,
            (audit::CAP + audit::CAP / 10).to_string().as_bytes(),
            (audit::CAP - 1).to_string().as_bytes(),
        ]);
    })?;
    committed(&replies)
}

pub(super) fn host(command: &str) -> std::process::ExitCode {
    use io::{IsTerminal, Read};
    let result = (|| -> io::Result<()> {
        let mut db = super::store()?;
        if command == "kit-status" {
            println!("{}", status(&mut db)?);
            return Ok(());
        }
        if io::stdin().is_terminal() {
            return Err(io::Error::other("supply private JSON on stdin"));
        }
        let mut bytes = Vec::new();
        io::stdin().take(8193).read_to_end(&mut bytes)?;
        if bytes.len() > 8192 {
            return Err(denied());
        }
        match command {
            "kit-activate" => activate(
                &mut db,
                serde_json::from_slice(&bytes).map_err(|_| denied())?,
            ),
            "kit-redeem" => redeem(
                &mut db,
                serde_json::from_slice(&bytes).map_err(|_| denied())?,
            ),
            _ => Err(denied()),
        }
    })();
    match result {
        Ok(()) => std::process::ExitCode::SUCCESS,
        Err(e) => {
            eprintln!("Recovery operation failed: {e}");
            std::process::ExitCode::FAILURE
        }
    }
}
