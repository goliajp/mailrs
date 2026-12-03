//! Installation-local service principals. A directory entry conveys no mail authority.
use super::{administrators::Administrator, change_audited_field};
use crate::families::audit;
use kevy_client::Connection;
use serde::{Deserialize, Serialize};
use std::io;

#[derive(Debug, Serialize, Deserialize)]
pub struct Service {
    pub id: String,
    pub name: String,
    pub created_at: i64,
    pub created_by: String,
    pub retired_at: Option<i64>,
    pub retired_by: Option<String>,
}

pub(super) fn directory(installation_id: &str) -> String {
    format!("{{admin:audit_log}}:management:v3:services:{installation_id}")
}

pub(super) fn decode(id: &[u8], bytes: &[u8]) -> io::Result<Service> {
    let service: Service = serde_json::from_slice(bytes)?;
    if service.id.as_bytes() != id || service.retired_at.is_some() != service.retired_by.is_some() {
        return Err(io::Error::new(
            io::ErrorKind::InvalidData,
            "invalid service record",
        ));
    }
    Ok(service)
}

pub fn list(db: &mut Connection, actor: &Administrator) -> io::Result<Vec<Service>> {
    let fields = db.hgetall(directory(&actor.installation_id).as_bytes())?;
    let pairs = fields.chunks_exact(2);
    if !pairs.remainder().is_empty() {
        return Err(io::Error::new(
            io::ErrorKind::InvalidData,
            "incomplete service directory",
        ));
    }
    let mut services = pairs
        .map(|pair| decode(&pair[0], &pair[1]))
        .collect::<io::Result<Vec<_>>>()?;
    services.sort_unstable_by(|a, b| (&a.name, &a.id).cmp(&(&b.name, &b.id)));
    Ok(services)
}

/// The caller supplies a fresh ID and reuses it when retrying the same creation.
pub fn create(
    db: &mut Connection,
    actor: &Administrator,
    id: &str,
    name: &str,
) -> io::Result<(Service, bool)> {
    let key = directory(&actor.installation_id);
    let now = chrono::Utc::now().timestamp();
    let candidate = Service {
        id: id.into(),
        name: name.into(),
        created_at: now,
        created_by: actor.id.clone(),
        retired_at: None,
        retired_by: None,
    };
    let fact = audit::prepare(db, &actor.id, "service.create", id, name, now)?;
    if change_audited_field(
        db,
        key.as_bytes(),
        id,
        None,
        Some(&serde_json::to_vec(&candidate)?),
        &fact,
    )? {
        return Ok((candidate, true));
    }
    let raw = db
        .hget(key.as_bytes(), id.as_bytes())?
        .ok_or_else(|| io::Error::other("service record disappeared"))?;
    let existing = decode(id.as_bytes(), &raw)?;
    if existing.retired_at.is_some() || existing.name != name || existing.created_by != actor.id {
        return Err(io::ErrorKind::AlreadyExists.into());
    }
    Ok((existing, false))
}

pub fn retire(db: &mut Connection, actor: &Administrator, id: &str) -> io::Result<bool> {
    let key = directory(&actor.installation_id);
    let Some(before) = db.hget(key.as_bytes(), id.as_bytes())? else {
        return Ok(false);
    };
    let mut service = decode(id.as_bytes(), &before)?;
    if service.retired_at.is_some() {
        return Ok(true);
    }
    let now = chrono::Utc::now().timestamp();
    service.retired_at = Some(now);
    service.retired_by = Some(actor.id.clone());
    let fact = audit::prepare(db, &actor.id, "service.retire", id, &service.name, now)?;
    if !change_audited_field(
        db,
        key.as_bytes(),
        id,
        Some(&before),
        Some(&serde_json::to_vec(&service)?),
        &fact,
    )? {
        // Retirement is the directory's only update. Check the winning record.
        let current = db
            .hget(key.as_bytes(), id.as_bytes())?
            .ok_or_else(|| io::Error::other("service record disappeared"))?;
        if decode(id.as_bytes(), &current)?.retired_at.is_none() {
            return Err(io::ErrorKind::AlreadyExists.into());
        }
    }
    Ok(true)
}
