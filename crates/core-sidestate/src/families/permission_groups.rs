//! Permission groups in the network kevy. Every reader and writer
//! (webapi's admin pages and MCP tools, fastcore's authorization check) uses these keys, so there is one
//! spelling:
//!   `admin:groups`                   hash id → group JSON
//!   `admin:groups:counter`           id counter
//!   `admin:groups:{id}:permissions`  set of permission strings
//!   `admin:groups:{id}:members`      set of member addresses
//!
//! Groups are few, so membership is answered by scanning every group; there
//! is no account → groups index to keep in step.

use std::fmt::Display;

use kevy_client::{Connection, KevyResult};
use mailrs_core_api::method::admin::{EffectivePermissionsResponse, GroupWire};

pub const GROUPS_KEY: &str = "admin:groups";
pub const GROUPS_COUNTER: &str = "admin:groups:counter";

pub fn permissions_key(id: impl Display) -> String {
    format!("admin:groups:{id}:permissions")
}

pub fn members_key(id: impl Display) -> String {
    format!("admin:groups:{id}:members")
}

/// A stored group row into the wire shape. Rows written before `domain` and
/// `is_builtin` existed lack them.
pub fn parse_group(v: &[u8]) -> Option<GroupWire> {
    let j: serde_json::Value = serde_json::from_slice(v).ok()?;
    group_from_json(&j)
}

fn group_from_json(j: &serde_json::Value) -> Option<GroupWire> {
    let text = |k: &str| j.get(k).and_then(|x| x.as_str());
    Some(GroupWire {
        id: j.get("id")?.as_i64()?,
        name: text("name").unwrap_or("").into(),
        domain: text("domain").map(String::from),
        description: text("description").unwrap_or("").into(),
        is_builtin: j
            .get("is_builtin")
            .and_then(|x| x.as_bool())
            .unwrap_or(false),
        created_at: j.get("created_at").and_then(|x| x.as_i64()).unwrap_or(0),
    })
}

pub fn directory_rows(conn: &mut Connection) -> KevyResult<Vec<serde_json::Value>> {
    let flat = conn.hgetall(GROUPS_KEY.as_bytes())?;
    Ok(flat
        .chunks_exact(2)
        .filter_map(|pair| {
            let row: serde_json::Value = serde_json::from_slice(&pair[1]).ok()?;
            let id = row["id"].as_i64()?;
            (pair[0] == id.to_string().as_bytes()).then_some(row)
        })
        .collect())
}

pub fn all_groups(conn: &mut Connection) -> KevyResult<Vec<GroupWire>> {
    Ok(directory_rows(conn)?
        .iter()
        .filter_map(group_from_json)
        .collect())
}

fn strings(raw: Vec<Vec<u8>>) -> Vec<String> {
    raw.into_iter()
        .map(|v| String::from_utf8_lossy(&v).into_owned())
        .collect()
}

pub fn group_permissions(conn: &mut Connection, id: i64) -> KevyResult<Vec<String>> {
    Ok(strings(conn.smembers(permissions_key(id).as_bytes())?))
}

pub fn group_members(conn: &mut Connection, id: i64) -> KevyResult<Vec<String>> {
    Ok(strings(conn.smembers(members_key(id).as_bytes())?))
}

/// The groups `address` is a member of, by id.
pub fn groups_of(conn: &mut Connection, address: &str) -> KevyResult<Vec<GroupWire>> {
    // addresses are matched without regard to case, the way a login is
    let mut out = Vec::new();
    for g in all_groups(conn)? {
        if group_members(conn, g.id)?
            .iter()
            .any(|m| m.eq_ignore_ascii_case(address))
        {
            out.push(g);
        }
    }
    out.sort_by_key(|g| g.id);
    Ok(out)
}

/// What group membership grants an account.
#[derive(Debug, Default)]
pub struct Membership {
    pub groups: Vec<GroupWire>,
    /// Union of the groups' permissions, sorted, no duplicates.
    pub permissions: Vec<String>,
}

pub fn membership(conn: &mut Connection, address: &str) -> KevyResult<Membership> {
    let groups = groups_of(conn, address)?;
    let mut permissions = Vec::new();
    for g in &groups {
        permissions.extend(group_permissions(conn, g.id)?);
    }
    permissions.sort();
    permissions.dedup();
    Ok(Membership {
        groups,
        permissions,
    })
}

/// What groups grant `address`, read from the network kevy at `url`.
/// Deliberate degradation: when it cannot be read the account keeps its own
/// permissions and loses only what groups grant, so a kevy-server outage
/// cannot lock every admin out. Logged at warn. Blocking.
pub fn membership_at(url: Option<&str>, address: &str) -> Membership {
    let Some(url) = url else {
        return Membership::default();
    };
    let read = Connection::connect(url).and_then(|mut c| membership(&mut c, address));
    match read {
        Ok(m) => m,
        Err(e) => {
            tracing::warn!(error = %e, %address, "permission groups unreadable; own permissions only");
            Membership::default()
        }
    }
}

impl Membership {
    /// Merge group grants into permissions for an existing mailbox principal.
    pub fn grant_to(self, mut perms: EffectivePermissionsResponse) -> EffectivePermissionsResponse {
        perms.permissions.extend(self.permissions);
        perms.permissions.sort();
        perms.permissions.dedup();
        for g in self.groups {
            if !perms.groups.iter().any(|have| have.id == g.id) {
                perms.groups.push(g);
            }
        }
        perms
    }
}

/// Create a group and return its row. `now` is unix seconds.
pub fn create(
    conn: &mut Connection,
    name: &str,
    description: &str,
    now: i64,
) -> KevyResult<serde_json::Value> {
    let id = conn.incr(GROUPS_COUNTER.as_bytes())?;
    // same row shape as `GroupWire`; only the builtin `super` group is
    // builtin. `domain` stays null: nothing scopes a group's permissions to
    // a domain, so a group that named one would still grant everywhere
    let row = serde_json::json!({
        "id": id,
        "name": name,
        "description": description,
        "domain": null,
        "is_builtin": false,
        "created_at": now,
    });
    // A restored counter can lag behind a surviving group or its grants.
    // Publish the row only if this ID and both child keys are unused.
    let groups = GROUPS_KEY.as_bytes();
    let field = id.to_string();
    let member_key = members_key(id);
    let perms_key = permissions_key(id);
    let children = [member_key.as_bytes(), perms_key.as_bytes()];
    let payload = row.to_string();
    let collision =
        || kevy_client::KevyError::Protocol(format!("permission group ID {id} is already in use"));
    if let Connection::Embedded(store) = conn {
        store.atomic_all_shards(|ctx| {
            if ctx.hget(groups, field.as_bytes())?.is_some() || ctx.exists(&children) != 0 {
                return Err(collision());
            }
            ctx.hset(groups, &[(field.as_bytes(), payload.as_bytes())])?;
            Ok(())
        })?;
    } else {
        conn.watch(&[groups, children[0], children[1]])?;
        let available = (|| -> KevyResult<bool> {
            Ok(conn.hget(groups, field.as_bytes())?.is_none() && conn.exists(&children)? == 0)
        })();
        if !matches!(available, Ok(true)) {
            conn.unwatch()?;
            available?;
            return Err(collision());
        }
        let mut tx = conn.multi()?;
        tx.queue(&[b"HSET", groups, field.as_bytes(), payload.as_bytes()])?;
        let mut replies = tx.exec_watched_typed()?.ok_or_else(|| {
            kevy_client::KevyError::Protocol(
                "permission groups changed during creation; retry".into(),
            )
        })?;
        replies.next_int()?;
    }
    Ok(row)
}

/// Delete a group with its permissions and members. `false` for a builtin
/// group, which stays.
pub fn delete(conn: &mut Connection, id: i64) -> KevyResult<bool> {
    let groups = GROUPS_KEY.as_bytes();
    let field = id.to_string();
    let permissions = permissions_key(id);
    let members = members_key(id);
    let children = [permissions.as_bytes(), members.as_bytes()];
    let removable = |value: Option<Vec<u8>>| -> KevyResult<bool> {
        let Some(bytes) = value else {
            return Ok(true);
        };
        let invalid = || {
            kevy_client::KevyError::Protocol(format!("invalid permission group row for ID {id}"))
        };
        let row: serde_json::Value = serde_json::from_slice(&bytes).map_err(|_| invalid())?;
        if row["id"].as_i64() != Some(id) {
            return Err(invalid());
        }
        match row.get("is_builtin") {
            None => Ok(true),
            Some(value) => value.as_bool().map(|builtin| !builtin).ok_or_else(invalid),
        }
    };
    if let Connection::Embedded(store) = conn {
        return store.atomic_all_shards(|ctx| {
            if !removable(ctx.hget(groups, field.as_bytes())?)? {
                return Ok(false);
            }
            ctx.hdel(groups, &[field.as_bytes()])?;
            ctx.del(&children);
            Ok(true)
        });
    }
    conn.watch(&[groups])?;
    let allowed = conn.hget(groups, field.as_bytes()).and_then(removable);
    if !matches!(allowed, Ok(true)) {
        conn.unwatch()?;
        return allowed;
    }
    let mut tx = conn.multi()?;
    tx.queue(&[b"HDEL", groups, field.as_bytes()])?;
    tx.queue(&[b"DEL", children[0], children[1]])?;
    let mut replies = tx.exec_watched_typed()?.ok_or_else(|| {
        kevy_client::KevyError::Protocol("permission groups changed during deletion; retry".into())
    })?;
    replies.next_int()?;
    replies.next_int()?;
    Ok(true)
}

/// Change the child set only while the group row exists. On the network
/// WATCH serializes the write against deletion of the parent row.
fn write_group_set(
    conn: &mut Connection,
    id: i64,
    key: &str,
    values: &[&[u8]],
    replace: bool,
) -> KevyResult<()> {
    let groups = GROUPS_KEY.as_bytes();
    let field = id.to_string();
    let key = key.as_bytes();
    let check = |row: Option<Vec<u8>>| {
        if row
            .as_deref()
            .and_then(parse_group)
            .is_some_and(|g| g.id == id)
        {
            Ok(())
        } else {
            Err(kevy_client::KevyError::Protocol(format!(
                "no permission group with ID {id}"
            )))
        }
    };
    if let Connection::Embedded(store) = conn {
        return store.atomic_all_shards(|ctx| {
            check(ctx.hget(groups, field.as_bytes())?)?;
            if replace {
                ctx.del(&[key]);
            }
            if !values.is_empty() {
                ctx.sadd(key, values)?;
            }
            Ok(())
        });
    }
    conn.watch(&[groups])?;
    if let Err(error) = conn.hget(groups, field.as_bytes()).and_then(check) {
        conn.unwatch()?;
        return Err(error);
    }
    let mut tx = conn.multi()?;
    if replace {
        tx.queue(&[b"DEL", key])?;
    }
    if !values.is_empty() {
        let mut insert = vec![b"SADD".as_slice(), key];
        insert.extend_from_slice(values);
        tx.queue(&insert)?;
    }
    let mut replies = tx.exec_watched_typed()?.ok_or_else(|| {
        kevy_client::KevyError::Protocol("permission groups changed during update; retry".into())
    })?;
    while replies.remaining() > 0 {
        replies.next_int()?;
    }
    Ok(())
}

/// Replace a group's permissions.
pub fn set_permissions(conn: &mut Connection, id: i64, permissions: &[String]) -> KevyResult<()> {
    let values: Vec<&[u8]> = permissions.iter().map(|s| s.as_bytes()).collect();
    write_group_set(conn, id, &permissions_key(id), &values, true)
}

pub fn add_member(conn: &mut Connection, id: i64, address: &str) -> KevyResult<()> {
    let canonical = address.trim().to_ascii_lowercase();
    write_group_set(conn, id, &members_key(id), &[canonical.as_bytes()], false)
}

pub fn remove_member(conn: &mut Connection, id: i64, address: &str) -> KevyResult<()> {
    let key = members_key(id);
    let canonical = address.trim().to_ascii_lowercase();
    let stored = conn.smembers(key.as_bytes())?;
    // Older writers preserved case. Remove all spellings that currently grant access.
    let mut variants = vec![canonical.as_bytes()];
    variants.extend(
        stored
            .iter()
            .map(Vec::as_slice)
            .filter(|v| *v != canonical.as_bytes() && v.eq_ignore_ascii_case(canonical.as_bytes())),
    );
    conn.srem(key.as_bytes(), &variants)?;
    Ok(())
}

#[cfg(test)]
mod tests;
