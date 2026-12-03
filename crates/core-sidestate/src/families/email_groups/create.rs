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
) -> KevyResult<Option<Value>> {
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
    let claims_address = |bytes: &[u8]| {
        serde_json::from_slice::<Value>(bytes).ok().and_then(|row| {
            row["address"]
                .as_str()
                .map(|current| current.trim().eq_ignore_ascii_case(address.trim()))
        }) == Some(true)
    };
    if let Connection::Embedded(store) = conn {
        let created = store.atomic_all_shards(|ctx| {
            if ctx.hget(groups, field)?.is_some()
                || ctx.hget(deleted, field)?.is_some()
                || ctx.exists(&[key]) != 0
            {
                return Err(collision());
            }
            if ctx
                .hgetall(groups)?
                .iter()
                .any(|(_, bytes)| claims_address(bytes))
            {
                return Ok(false);
            }
            ctx.hset(groups, &[(field, &data)])?;
            if !refs.is_empty() {
                ctx.sadd(key, &refs)?;
            }
            Ok(true)
        })?;
        if !created {
            return Ok(None);
        }
    } else {
        conn.watch(&[groups, deleted, key])?;
        let available = (|| -> KevyResult<bool> {
            if conn.hget(groups, field)?.is_some()
                || conn.hget(deleted, field)?.is_some()
                || conn.exists(&[key])? != 0
            {
                return Err(collision());
            }
            Ok(!conn
                .hgetall(groups)?
                .chunks_exact(2)
                .any(|pair| claims_address(&pair[1])))
        })();
        if !matches!(available, Ok(true)) {
            conn.unwatch()?;
            available?;
            return Ok(None);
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
    Ok(Some(row))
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
        let row = create(&mut c, "new@x", "x", "new", "", &members, 1)
            .unwrap()
            .unwrap();
        assert!(
            create(&mut c, "NEW@x", "x", "duplicate", "", &[], 2)
                .unwrap()
                .is_none()
        );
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
