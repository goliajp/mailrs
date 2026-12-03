//! Group edits check the directory and grants in the same transaction as the write.
use super::{GROUPS_KEY, members_key, permissions_key};
use kevy_client::{Connection, KevyError, KevyResult};

pub const MAILBOX_GRANTS: &[&str] = &["mail.read", "mail.send"];

#[derive(Clone, Copy)]
pub enum Edit<'a> {
    Permissions(&'a [String]),
    Add(&'a str),
    Remove(&'a str),
}

#[derive(Debug, PartialEq, Eq)]
pub enum EditResult {
    Applied,
    Missing,
    Protected,
}

fn permitted(edit: Edit<'_>, current: &[Vec<u8>]) -> bool {
    let ordinary = |grant: &[u8]| MAILBOX_GRANTS.iter().any(|p| p.as_bytes() == grant);
    match edit {
        Edit::Permissions(wanted) => wanted.iter().all(|grant| {
            ordinary(grant.as_bytes()) || current.iter().any(|old| old == grant.as_bytes())
        }),
        Edit::Add(_) => current.iter().all(|grant| ordinary(grant)),
        Edit::Remove(_) => true,
    }
}

fn apply(conn: &mut Connection, id: i64, edit: Edit<'_>, managed: bool) -> KevyResult<EditResult> {
    let groups = GROUPS_KEY.as_bytes();
    let field = id.to_string();
    let grants = permissions_key(id);
    let members = members_key(id);
    let key = if matches!(edit, Edit::Permissions(_)) {
        grants.as_bytes()
    } else {
        members.as_bytes()
    };
    let check = |bytes: Option<Vec<u8>>, current: &[Vec<u8>]| -> KevyResult<EditResult> {
        // Legacy cleanup must also remove stale addresses from orphan sets.
        if !managed && matches!(edit, Edit::Remove(_)) {
            return Ok(EditResult::Applied);
        }
        let Some(bytes) = bytes else {
            return Ok(EditResult::Missing);
        };
        let row: serde_json::Value = serde_json::from_slice(&bytes)
            .map_err(|_| KevyError::Protocol("invalid permission group".into()))?;
        if row["id"].as_i64() != Some(id) {
            return Ok(EditResult::Missing);
        }
        if managed
            && (row
                .get("is_builtin")
                .is_some_and(|v| v.as_bool() != Some(false))
                || !permitted(edit, current))
        {
            return Ok(EditResult::Protected);
        }
        Ok(EditResult::Applied)
    };
    let values = |stored: Vec<Vec<u8>>| -> Vec<Vec<u8>> {
        match edit {
            Edit::Permissions(grants) => grants.iter().map(|p| p.as_bytes().to_vec()).collect(),
            Edit::Add(address) => vec![address.trim().to_ascii_lowercase().into_bytes()],
            Edit::Remove(address) => stored
                .into_iter()
                .filter(|v| v.eq_ignore_ascii_case(address.trim().as_bytes()))
                .collect(),
        }
    };
    let replace = matches!(edit, Edit::Permissions(_));
    let remove = matches!(edit, Edit::Remove(_));
    let read_grants = managed && !remove;
    if let Connection::Embedded(store) = conn {
        return store.atomic_all_shards(|ctx| {
            let current = if read_grants {
                ctx.smembers(grants.as_bytes())?
            } else {
                vec![]
            };
            let allowed = check(ctx.hget(groups, field.as_bytes())?, &current)?;
            if allowed != EditResult::Applied {
                return Ok(allowed);
            }
            let values = values(if remove { ctx.smembers(key)? } else { vec![] });
            let refs: Vec<_> = values.iter().map(Vec::as_slice).collect();
            if replace {
                ctx.del(&[key]);
            }
            if !refs.is_empty() {
                if remove {
                    ctx.srem(key, &refs)?;
                } else {
                    ctx.sadd(key, &refs)?;
                }
            }
            Ok(EditResult::Applied)
        });
    }
    conn.watch(&[groups, grants.as_bytes(), members.as_bytes()])?;
    let checked = (|| -> KevyResult<_> {
        let current = if read_grants {
            conn.smembers(grants.as_bytes())?
        } else {
            vec![]
        };
        let allowed = check(conn.hget(groups, field.as_bytes())?, &current)?;
        let stored = if remove && allowed == EditResult::Applied {
            conn.smembers(key)?
        } else {
            vec![]
        };
        Ok((allowed, values(stored)))
    })();
    let Ok((EditResult::Applied, values)) = checked else {
        conn.unwatch()?;
        return checked.map(|(result, _)| result);
    };
    let mut tx = conn.multi()?;
    if replace {
        tx.queue(&[b"DEL", key])?;
    }
    if !values.is_empty() {
        let op = if remove { b"SREM" } else { b"SADD" };
        let mut args = vec![op.as_slice(), key];
        args.extend(values.iter().map(Vec::as_slice));
        tx.queue(&args)?;
    }
    let mut replies = tx.exec_watched_typed()?.ok_or_else(|| {
        KevyError::Protocol("permission group changed during update; retry".into())
    })?;
    while replies.remaining() > 0 {
        replies.next_int()?;
    }
    Ok(EditResult::Applied)
}

pub fn edit_mailbox_group(
    conn: &mut Connection,
    id: i64,
    edit: Edit<'_>,
) -> KevyResult<EditResult> {
    apply(conn, id, edit, true)
}

fn legacy_edit(conn: &mut Connection, id: i64, edit: Edit<'_>) -> KevyResult<()> {
    match apply(conn, id, edit, false)? {
        EditResult::Applied => Ok(()),
        EditResult::Missing if matches!(edit, Edit::Remove(_)) => Ok(()),
        _ => Err(KevyError::Protocol(format!(
            "no permission group with ID {id}"
        ))),
    }
}

pub fn set_permissions(conn: &mut Connection, id: i64, permissions: &[String]) -> KevyResult<()> {
    legacy_edit(conn, id, Edit::Permissions(permissions))
}
pub fn add_member(conn: &mut Connection, id: i64, address: &str) -> KevyResult<()> {
    legacy_edit(conn, id, Edit::Add(address))
}
pub fn remove_member(conn: &mut Connection, id: i64, address: &str) -> KevyResult<()> {
    legacy_edit(conn, id, Edit::Remove(address))
}
