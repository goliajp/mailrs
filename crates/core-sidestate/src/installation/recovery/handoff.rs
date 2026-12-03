//! Both participants authenticate as named instance administrators. The host
//! stages proofs from a separately encrypted kit, never the recovery codes.
use super::{Activation, ActiveKit, committed, denied, hex_field};
use crate::{
    families::audit,
    installation::{self, administrators, login},
    keys::admin::AUDIT_LOG,
};
use kevy_client::Connection;
use serde::{Deserialize, Serialize};
use std::io;

const FIELD: &str = "ownership-handoff";
const VALID_SECONDS: i64 = 3600;

#[derive(Deserialize, Serialize, Clone)]
pub struct Offer {
    pub id: String,
    pub from_id: String,
    pub to_id: String,
    pub to_username: String,
    pub revision: u64,
    pub expires_at: i64,
}

#[derive(Deserialize, Serialize)]
struct Pending {
    offer: Offer,
    epoch: Option<String>,
    kit: Option<Activation>,
}

struct State {
    owner: administrators::Owner,
    key: String,
    epoch: Option<String>,
    raw: Option<Vec<u8>>,
    pending: Option<Pending>,
}

impl State {
    fn read(db: &mut Connection) -> io::Result<Self> {
        let installation = installation::load(db)?;
        let owner = administrators::owner(db, &installation)?;
        let key = login::authority_key(&installation.installation_id);
        let epoch = login::session_epoch(db, &installation.installation_id)?;
        let raw = db.hget(key.as_bytes(), FIELD.as_bytes())?;
        let pending = raw
            .as_deref()
            .map(serde_json::from_slice::<Pending>)
            .transpose()?
            .filter(|p| {
                p.offer.expires_at > chrono::Utc::now().timestamp()
                    && p.offer.revision == owner.revision
                    && p.epoch == epoch
                    && p.offer.from_id == owner.admin.id
            });
        Ok(Self {
            owner,
            key,
            epoch,
            raw,
            pending,
        })
    }

    fn requested(&self, id: &str) -> io::Result<&Pending> {
        self.pending
            .as_ref()
            .filter(|p| p.offer.id == id)
            .ok_or_else(conflict)
    }

    fn save(
        &self,
        db: &mut Connection,
        actor: &str,
        action: &str,
        offer: &Offer,
        next: Option<&Pending>,
    ) -> io::Result<()> {
        let row = audit::prepare(
            db,
            actor,
            action,
            &offer.to_id,
            &serde_json::to_string(offer)?,
            chrono::Utc::now().timestamp(),
        )?;
        let next = next.map(serde_json::to_vec).transpose()?;
        if installation::change_guarded_field(
            db,
            self.key.as_bytes(),
            FIELD,
            self.raw.as_deref(),
            next.as_deref(),
            &row,
            Some((self.key.as_bytes(), b"owner", &self.owner.raw)),
        )? {
            Ok(())
        } else {
            Err(conflict())
        }
    }
}
fn conflict() -> io::Error {
    io::Error::new(
        io::ErrorKind::AlreadyExists,
        "ownership handoff changed or expired",
    )
}

pub fn status(db: &mut Connection) -> io::Result<serde_json::Value> {
    let s = State::read(db)?;
    Ok(
        serde_json::json!({"owner":s.owner.admin,"revision":s.owner.revision,
        "offer":s.pending.as_ref().map(|p| &p.offer),
        "generation":s.pending.as_ref().and_then(|p|p.kit.as_ref()).map(|k|&k.generation)}),
    )
}

pub fn begin(
    db: &mut Connection,
    actor: &str,
    revision: u64,
    username: &str,
    target: &str,
) -> io::Result<Offer> {
    let s = State::read(db)?;
    if s.owner.admin.id != actor || target == actor {
        return Err(denied());
    }
    if revision != s.owner.revision {
        return Err(conflict());
    }
    let (candidate, _) = login::registered(db, username)?;
    if candidate.id != target
        || candidate.scope != mailrs_core_api::management::ManagementScope::Instance
    {
        return Err(denied());
    }
    if let Some(existing) = s.pending.as_ref() {
        return if existing.offer.to_id == target {
            Ok(existing.offer.clone())
        } else {
            Err(conflict())
        };
    }
    let offer = Offer {
        id: installation::new_id()?,
        from_id: actor.to_owned(),
        to_id: candidate.id,
        to_username: candidate.username,
        revision,
        expires_at: chrono::Utc::now().timestamp() + VALID_SECONDS,
    };
    let next = Pending {
        offer: offer.clone(),
        epoch: s.epoch.clone(),
        kit: None,
    };
    s.save(db, actor, "management.ownership.offer", &offer, Some(&next))?;
    Ok(offer)
}

pub fn cancel(db: &mut Connection, actor: &str, id: &str) -> io::Result<()> {
    let s = State::read(db)?;
    let p = s.requested(id)?;
    if actor != p.offer.from_id && actor != p.offer.to_id {
        return Err(denied());
    }
    s.save(db, actor, "management.ownership.cancel", &p.offer, None)
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Stage {
    pub id: String,
    pub kit: Activation,
}

/// Available only through the host recovery utility.
pub fn stage(db: &mut Connection, request: Stage) -> io::Result<()> {
    let s = State::read(db)?;
    let p = s.requested(&request.id)?;
    let k = &request.kit;
    if k.owner_id != p.offer.to_id
        || k.installation != s.owner.admin.installation_id
        || k.previous_epoch != p.epoch
        || !k.valid_material()
    {
        return Err(denied());
    }
    if let Some((_, active)) = super::read(db, &s.key)?
        && (active.generation == k.generation
            || active.custodian == k.custodian
            || !active.proofs.is_disjoint(&k.proofs))
    {
        return Err(denied());
    }
    if let Some(old) = &p.kit {
        return if serde_json::to_vec(old)? == serde_json::to_vec(k)? {
            Ok(())
        } else {
            Err(conflict())
        };
    }
    let next = Pending {
        offer: p.offer.clone(),
        epoch: p.epoch.clone(),
        kit: Some(request.kit),
    };
    s.save(
        db,
        "installation-owner",
        "management.ownership.kit_staged",
        &p.offer,
        Some(&next),
    )
}

/// Acceptance consumes one proof from the new kit. The owner binding, epoch
/// and new kit change in the same operation as the audit fact.
pub fn accept(db: &mut Connection, actor: &str, id: &str, proof: &str) -> io::Result<()> {
    let s = State::read(db)?;
    let p = s.requested(id)?;
    if actor != p.offer.to_id || !hex_field(proof, 64) {
        return Err(denied());
    }
    let k = p.kit.as_ref().ok_or_else(conflict)?;
    let mut proofs = k.proofs.clone();
    if !proofs.remove(&super::proof_digest(proof)) {
        return Err(denied());
    }
    let (candidate, _) = login::registered(db, &p.offer.to_username)?;
    if candidate.id != actor {
        return Err(denied());
    }
    let installation = installation::load(db)?;
    let (directory, binding) = administrators::instance_snapshot(db, &installation, &candidate)?;
    let successor = s.owner.successor(&candidate)?;
    let epoch = installation::new_id()?;
    let kit = serde_json::to_vec(&ActiveKit {
        owner_id: Some(actor.to_owned()),
        epoch: epoch.clone(),
        generation: k.generation.clone(),
        custodian: k.custodian.clone(),
        proofs,
    })?;
    let fact = audit::prepare(
        db,
        actor,
        "management.ownership.accept",
        &p.offer.from_id,
        &serde_json::to_string(&p.offer)?,
        chrono::Utc::now().timestamp(),
    )?;
    const ACCEPT:&[u8]=br#"
if redis.call('HGET',KEYS[1],'owner') ~= ARGV[1] or redis.call('HGET',KEYS[1],'ownership-handoff') ~= ARGV[2]
or (redis.call('HGET',KEYS[1],'session-epoch') or '') ~= ARGV[3]
or redis.call('HGET',KEYS[3],ARGV[4]) ~= ARGV[5] then return 0 end
if tonumber(redis.call('TIME')[1]) >= tonumber(ARGV[11]) then return 0 end
local n=redis.call('LPUSH',KEYS[2],ARGV[9])
redis.call('HSET',KEYS[1],'owner',ARGV[6],'session-epoch',ARGV[7],'recovery-kit',ARGV[8])
redis.call('HDEL',KEYS[1],'ownership-handoff')
if n > tonumber(ARGV[10]) then redis.call('LTRIM',KEYS[2],0,tonumber(ARGV[10])-1) end
return 1"#;
    let reply = db.pipeline(|tx| {
        tx.cmd(&[
            b"EVAL",
            ACCEPT,
            b"3",
            s.key.as_bytes(),
            AUDIT_LOG,
            directory.as_bytes(),
            &s.owner.raw,
            s.raw.as_deref().unwrap_or_default(),
            s.epoch.as_deref().unwrap_or_default().as_bytes(),
            candidate.username.as_bytes(),
            &binding,
            &successor,
            epoch.as_bytes(),
            &kit,
            &fact,
            audit::CAP.to_string().as_bytes(),
            p.offer.expires_at.to_string().as_bytes(),
        ]);
    })?;
    committed(&reply)
}
