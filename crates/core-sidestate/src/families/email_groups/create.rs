//! Publish a distribution group and its initial member list together.
use kevy_client::{Connection, KevyError, KevyResult};
use serde_json::Value;

use super::{COUNTER_KEY, GROUPS_KEY, members_key};
use crate::families::account_purge::pending;

pub fn create(
    conn: &mut Connection,
    address: &str,
    domain: &str,
    name: &str,
    description: &str,
    members: &[String],
    now: i64,
) -> KevyResult<Value> {
    let id = conn.incr(COUNTER_KEY.as_bytes())?;
    if id <= 0 {
        return Err(KevyError::Protocol("invalid email group counter".into()));
    }
    let row = serde_json::json!({
        "id": id, "address": address, "domain": domain,
        "name": name, "description": description, "created_at": now,
    });
    let data = serde_json::to_vec(&row).expect("JSON value serializes");
    let field = id.to_string();
    let field = field.as_bytes();
    let groups = GROUPS_KEY.as_bytes();
    let deleted = pending::GROUPS_KEY.as_bytes();
    let key = members_key(id);
    let key = key.as_bytes();
    let refs: Vec<_> = members.iter().map(String::as_bytes).collect();
    let collision = || KevyError::Protocol(format!("email group ID {id} is already in use"));
    if let Connection::Embedded(store) = conn {
        store.atomic_all_shards(|ctx| {
            if ctx.hget(groups, field)?.is_some()
                || ctx.hget(deleted, field)?.is_some()
                || ctx.exists(&[key]) != 0
            {
                return Err(collision());
            }
            ctx.hset(groups, &[(field, &data)])?;
            if !refs.is_empty() {
                ctx.sadd(key, &refs)?;
            }
            Ok(())
        })?;
    } else {
        conn.watch(&[groups, deleted, key])?;
        let available = (|| -> KevyResult<bool> {
            Ok(conn.hget(groups, field)?.is_none()
                && conn.hget(deleted, field)?.is_none()
                && conn.exists(&[key])? == 0)
        })();
        if !matches!(available, Ok(true)) {
            conn.unwatch()?;
            available?;
            return Err(collision());
        }
        let mut tx = conn.multi()?;
        tx.queue(&[b"HSET", groups, field, &data])?;
        if !refs.is_empty() {
            let mut args = vec![b"SADD".as_slice(), key];
            args.extend_from_slice(&refs);
            tx.queue(&args)?;
        }
        let mut replies = tx.exec_watched_typed()?.ok_or_else(|| {
            KevyError::Protocol("email groups changed during creation; retry".into())
        })?;
        replies.next_int()?;
        if !refs.is_empty() {
            replies.next_int()?;
        }
    }
    Ok(row)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn stale_counter_skips_live_members_and_retained_state_without_overwriting() {
        let mut c = Connection::connect("mem://email-group-create-collisions").unwrap();
        c.hset(GROUPS_KEY.as_bytes(), &[(b"1", b"existing")])
            .unwrap();
        c.sadd(members_key(2).as_bytes(), &[b"existing"]).unwrap();
        c.hset(pending::GROUPS_KEY.as_bytes(), &[(b"3", b"retained")])
            .unwrap();
        for _ in 0..3 {
            assert!(create(&mut c, "new@x", "x", "new", "", &[], 1).is_err());
        }
        let members = ["reader@x".into()];
        let row = create(&mut c, "new@x", "x", "new", "", &members, 1).unwrap();
        assert_eq!(row["id"], 4);
        assert_eq!(
            c.smembers(members_key(4).as_bytes()).unwrap(),
            [b"reader@x"]
        );
        assert_eq!(
            c.hget(GROUPS_KEY.as_bytes(), b"1").unwrap().unwrap(),
            b"existing"
        );
        assert_eq!(
            c.smembers(members_key(2).as_bytes()).unwrap(),
            [b"existing"]
        );
        assert_eq!(
            c.hget(pending::GROUPS_KEY.as_bytes(), b"3")
                .unwrap()
                .unwrap(),
            b"retained"
        );
    }
}
