//! A mailbox owner's finite, explicit consent for a registered service.
//! The mailbox directory identity, not a reusable address, owns the grant.
pub mod credentials;
use super::{change_audited_field, change_guarded_field, load, login::authority_key, services};
use crate::families::audit;
use kevy_client::Connection;
use mailrs_core_api::method::admin::AccountIdentity;
use serde::{Deserialize, Serialize};
use std::io;

#[derive(Clone, Copy, Debug, Deserialize, Serialize, PartialEq, Eq, PartialOrd, Ord)]
#[serde(rename_all = "snake_case")]
pub enum Action {
    ListConversations,
    ReadConversation,
    SendMail,
}

#[derive(Debug, Deserialize, Serialize)]
pub struct Grant {
    pub id: String,
    pub service_id: String,
    pub service_name: String,
    pub owner: AccountIdentity,
    pub actions: Vec<Action>,
    #[serde(default)]
    pub send_as: Vec<String>,
    pub expires_at: i64,
    pub created_at: i64,
    pub revoked_at: Option<i64>,
    #[serde(default)]
    pub(crate) epoch: Option<String>,
    #[serde(default)]
    credential: Option<credentials::Credential>,
    #[serde(default)]
    owner_epoch: Option<String>,
}

impl Grant {
    pub fn credential_id(&self) -> Option<&str> {
        self.credential.as_ref().map(|c| c.id.as_str())
    }
}

/// Routine operator session rotation leaves mailbox consents in place.
fn restore_epoch(db: &mut Connection, installation: &str) -> io::Result<Option<String>> {
    db.hget(authority_key(installation).as_bytes(), b"service-epoch")?
        .map(|v| String::from_utf8(v).map_err(io::Error::other))
        .transpose()
}

fn owner_epoch_field(owner: AccountIdentity) -> String {
    let [principal, mailbox] = owner.credential_owner();
    format!("service-consent-epoch:{principal}:{mailbox}")
}

fn owner_epoch(
    db: &mut Connection,
    installation: &str,
    owner: AccountIdentity,
) -> io::Result<Option<String>> {
    db.hget(
        authority_key(installation).as_bytes(),
        owner_epoch_field(owner).as_bytes(),
    )?
    .map(|v| String::from_utf8(v).map_err(io::Error::other))
    .transpose()
}

/// Invalidate all previous service consents for just this mailbox, including
/// consents for which a credential has not been issued yet.
pub fn invalidate_for_mailbox(
    db: &mut Connection,
    actor: &str,
    owner: AccountIdentity,
) -> io::Result<()> {
    let installation = match load(db) {
        Ok(record) => record.installation_id,
        Err(err) if err.kind() == io::ErrorKind::NotFound => return Ok(()),
        Err(err) => return Err(err),
    };
    let key = authority_key(&installation);
    let field = owner_epoch_field(owner);
    let previous = db.hget(key.as_bytes(), field.as_bytes())?;
    let next = super::new_id()?;
    let fact = audit::prepare(
        db,
        actor,
        "service.consent.reset",
        &owner.mailbox_id.0.to_string(),
        &owner.principal_id.0.to_string(),
        chrono::Utc::now().timestamp(),
    )?;
    if !change_audited_field(
        db,
        key.as_bytes(),
        &field,
        previous.as_deref(),
        Some(next.as_bytes()),
        &fact,
    )? {
        return Err(io::ErrorKind::AlreadyExists.into());
    }
    Ok(())
}

fn directory(installation: &str, owner: AccountIdentity) -> String {
    let [principal, mailbox] = owner.credential_owner();
    format!("{{admin:audit_log}}:management:v3:grants:{installation}:{principal}:{mailbox}")
}

fn decode(id: &[u8], owner: AccountIdentity, raw: &[u8]) -> io::Result<Grant> {
    let row: Grant = serde_json::from_slice(raw)?;
    if row.id.as_bytes() != id || row.owner != owner || row.actions.is_empty() {
        return Err(io::Error::new(
            io::ErrorKind::InvalidData,
            "invalid service grant",
        ));
    }
    Ok(row)
}

#[derive(Serialize)]
#[serde(rename_all = "snake_case")]
pub enum Status {
    Active,
    Revoked,
    Expired,
    Restored,
    Retired,
}

pub fn list(db: &mut Connection, owner: AccountIdentity) -> io::Result<Vec<(Grant, Status)>> {
    let installation = load(db)?.installation_id;
    let fields = db.hgetall(directory(&installation, owner).as_bytes())?;
    let pairs = fields.chunks_exact(2);
    if !pairs.remainder().is_empty() {
        return Err(io::Error::other("incomplete service grant directory"));
    }
    let mut rows = pairs
        .map(|r| decode(&r[0], owner, &r[1]))
        .collect::<io::Result<Vec<_>>>()?;
    rows.sort_unstable_by(|a, b| b.created_at.cmp(&a.created_at).then(a.id.cmp(&b.id)));
    let epoch = restore_epoch(db, &installation)?;
    let current_owner_epoch = owner_epoch(db, &installation, owner)?;
    let now = chrono::Utc::now().timestamp();
    let services_dir = services::directory(&installation);
    rows.into_iter()
        .map(|row| {
            let status = if row.revoked_at.is_some() || row.owner_epoch != current_owner_epoch {
                Status::Revoked
            } else if row.expires_at <= now {
                Status::Expired
            } else if row.epoch != epoch {
                Status::Restored
            } else {
                match db.hget(services_dir.as_bytes(), row.service_id.as_bytes())? {
                    Some(raw)
                        if services::decode(row.service_id.as_bytes(), &raw)?
                            .retired_at
                            .is_none() =>
                    {
                        Status::Active
                    }
                    _ => Status::Retired,
                }
            };
            Ok((row, status))
        })
        .collect()
}

pub fn consent(
    db: &mut Connection,
    owner: AccountIdentity,
    id: &str,
    service: &str,
    mut actions: Vec<Action>,
    send_as: Vec<String>,
    expires_at: i64,
) -> io::Result<(Grant, bool)> {
    actions.sort_unstable();
    actions.dedup();
    let now = chrono::Utc::now().timestamp();
    if actions.is_empty()
        || expires_at <= now
        || (!send_as.is_empty() && !actions.contains(&Action::SendMail))
    {
        return Err(io::ErrorKind::InvalidInput.into());
    }
    let installation = load(db)?.installation_id;
    let dir = services::directory(&installation);
    let raw = db
        .hget(dir.as_bytes(), service.as_bytes())?
        .ok_or(io::ErrorKind::NotFound)?;
    let registration = services::decode(service.as_bytes(), &raw)?;
    if registration.retired_at.is_some() {
        return Err(io::ErrorKind::NotFound.into());
    }
    let key = directory(&installation, owner);
    let grant = Grant {
        id: id.into(),
        service_id: service.into(),
        service_name: registration.name,
        owner,
        actions,
        send_as,
        expires_at,
        created_at: now,
        revoked_at: None,
        credential: None,
        owner_epoch: owner_epoch(db, &installation, owner)?,
        epoch: restore_epoch(db, &installation)?,
    };
    let fact = audit::prepare(
        db,
        &owner.principal_id.0.to_string(),
        "service.consent",
        id,
        &serde_json::to_string(
            &serde_json::json!({"service_id":service, "mailbox_id":owner.mailbox_id,"actions":grant.actions,"send_as":grant.send_as,"expires_at":expires_at}),
        )?,
        now,
    )?;
    if change_guarded_field(
        db,
        key.as_bytes(),
        id,
        None,
        Some(&serde_json::to_vec(&grant)?),
        &fact,
        Some((dir.as_bytes(), service.as_bytes(), &raw)),
    )? {
        return Ok((grant, true));
    }
    if let Some(stored) = db.hget(key.as_bytes(), id.as_bytes())? {
        let previous = decode(id.as_bytes(), owner, &stored)?;
        if previous.revoked_at.is_none()
            && previous.service_id == service
            && previous.actions == grant.actions
            && previous.send_as == grant.send_as
            && previous.expires_at == expires_at
            && previous.owner_epoch == grant.owner_epoch
            && previous.epoch == grant.epoch
        {
            return Ok((previous, false));
        }
    }
    Err(io::ErrorKind::AlreadyExists.into())
}

pub fn revoke(db: &mut Connection, owner: AccountIdentity, id: &str) -> io::Result<()> {
    let installation = load(db)?.installation_id;
    let key = directory(&installation, owner);
    let before = db
        .hget(key.as_bytes(), id.as_bytes())?
        .ok_or(io::ErrorKind::NotFound)?;
    let mut row = decode(id.as_bytes(), owner, &before)?;
    if row.revoked_at.is_some() {
        return Ok(());
    }
    let now = chrono::Utc::now().timestamp();
    row.revoked_at = Some(now);
    let fact = audit::prepare(
        db,
        &owner.principal_id.0.to_string(),
        "service.consent.revoke",
        id,
        &row.service_id,
        now,
    )?;
    if !change_audited_field(
        db,
        key.as_bytes(),
        id,
        Some(&before),
        Some(&serde_json::to_vec(&row)?),
        &fact,
    )? {
        let raw = db
            .hget(key.as_bytes(), id.as_bytes())?
            .ok_or(io::ErrorKind::NotFound)?;
        if decode(id.as_bytes(), owner, &raw)?.revoked_at.is_none() {
            return Err(io::ErrorKind::AlreadyExists.into());
        }
    }
    Ok(())
}
