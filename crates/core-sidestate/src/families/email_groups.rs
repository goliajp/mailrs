//! Email groups (distribution lists) in the network kevy:
//!   `admin:email-groups`              hash id → JSON row (id, address, domain, name, …)
//!   `admin:email-groups:counter`      id counter
//!   `admin:email-group:{id}:members`  set of member addresses
//!
//! Members live only in the set, never in the row. webapi writes these
//! keys; the spool drain reads them to expand a group address. A row with
//! `"shared": true` is a team inbox: its local members share assignment,
//! notes and presence on the mail it receives (`super::shared_inbox`).

mod create;
pub use create::create;

use kevy_client::Connection;

pub const GROUPS_KEY: &str = "admin:email-groups";
pub const COUNTER_KEY: &str = "admin:email-groups:counter";

pub fn members_key(id: impl std::fmt::Display) -> String {
    format!("admin:email-group:{id}:members")
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Group {
    pub id: i64,
    pub address: String,
    pub members: Vec<String>,
    /// A team inbox, not only a distribution list.
    pub shared: bool,
}

fn parse_row(id: i64, bytes: &[u8]) -> Option<serde_json::Value> {
    let row: serde_json::Value = serde_json::from_slice(bytes).ok()?;
    (row.get("id")?.as_i64()? == id).then_some(row)
}

fn rows(flat: &[Vec<u8>]) -> impl Iterator<Item = serde_json::Value> + '_ {
    flat.chunks_exact(2).filter_map(|pair| {
        let key = std::str::from_utf8(&pair[0]).ok()?;
        let id: i64 = key.parse().ok()?;
        if key != id.to_string() {
            return None;
        }
        parse_row(id, &pair[1])
    })
}

/// The same live directory rows used to resolve delivery and group senders.
pub fn list(conn: &mut Connection) -> std::io::Result<Vec<serde_json::Value>> {
    Ok(rows(&conn.hgetall(GROUPS_KEY.as_bytes())?).collect())
}

fn shared_in(row: &serde_json::Value) -> bool {
    row.get("shared").and_then(|v| v.as_bool()) == Some(true)
}

/// Whether group `id` exists and is a team inbox.
pub fn is_shared(conn: &mut Connection, id: i64) -> std::io::Result<bool> {
    Ok(conn
        .hget(GROUPS_KEY.as_bytes(), id.to_string().as_bytes())?
        .and_then(|v| parse_row(id, &v))
        .is_some_and(|r| shared_in(&r)))
}

/// Turn group `id`'s team inbox on or off; false when there is no such
/// group.
pub fn set_shared(conn: &mut Connection, id: i64, shared: bool) -> std::io::Result<bool> {
    let key = GROUPS_KEY.as_bytes();
    let field = id.to_string();
    let field = field.as_bytes();
    let update = |bytes: Option<Vec<u8>>| {
        let mut row = parse_row(id, &bytes?)?;
        row["shared"] = serde_json::Value::Bool(shared);
        Some(row.to_string())
    };
    if let Connection::Embedded(store) = conn {
        return store
            .atomic_all_shards(|ctx| {
                let Some(body) = update(ctx.hget(key, field)?) else {
                    return Ok(false);
                };
                ctx.hset(key, &[(field, body.as_bytes())])?;
                Ok(true)
            })
            .map_err(std::io::Error::from);
    }
    conn.watch(&[key])?;
    let current = conn.hget(key, field);
    let body = match current {
        Ok(bytes) => update(bytes),
        Err(err) => {
            conn.unwatch()?;
            return Err(err.into());
        }
    };
    let Some(body) = body else {
        conn.unwatch()?;
        return Ok(false);
    };
    let mut tx = conn.multi()?;
    tx.queue(&[b"HSET", key, field, body.as_bytes()])?;
    let mut replies = tx.exec_watched_typed()?.ok_or_else(|| {
        std::io::Error::other("email groups changed while setting shared status; retry")
    })?;
    replies.next_int()?;
    Ok(true)
}

/// Add a delivery address while the parent group still exists, including
/// when deletion and membership changes arrive on different connections.
pub fn add_member(conn: &mut Connection, id: i64, address: &str) -> std::io::Result<bool> {
    let groups = GROUPS_KEY.as_bytes();
    let field = id.to_string();
    let key = members_key(id);
    let members = [address.as_bytes()];
    let valid = |bytes: Option<Vec<u8>>| bytes.and_then(|b| parse_row(id, &b)).is_some();
    if let Connection::Embedded(store) = conn {
        return store
            .atomic_all_shards(|ctx| {
                if !valid(ctx.hget(groups, field.as_bytes())?) {
                    return Ok(false);
                }
                ctx.sadd(key.as_bytes(), &members)?;
                Ok(true)
            })
            .map_err(std::io::Error::from);
    }
    conn.watch(&[groups])?;
    let exists = conn.hget(groups, field.as_bytes()).map(valid);
    if !matches!(exists, Ok(true)) {
        conn.unwatch()?;
        return Ok(exists?);
    }
    let mut tx = conn.multi()?;
    tx.queue(&[b"SADD", key.as_bytes(), address.as_bytes()])?;
    let mut replies = tx.exec_watched_typed()?.ok_or_else(|| {
        std::io::Error::other("email groups changed while adding a member; retry")
    })?;
    replies.next_int()?;
    Ok(true)
}

/// Whether `user` is, right now, a member of team inbox `id`: the group is
/// shared and its member set names the address (ASCII case-insensitively).
/// Read on every use, so a member taken out loses the team at once.
pub fn is_team_member(conn: &mut Connection, id: i64, user: &str) -> std::io::Result<bool> {
    if !is_shared(conn, id)? {
        return Ok(false);
    }
    Ok(conn
        .smembers(members_key(id).as_bytes())?
        .iter()
        .any(|m| std::str::from_utf8(m).is_ok_and(|m| m.trim().eq_ignore_ascii_case(user.trim()))))
}

/// The group whose address is `addr` (compared ASCII case-insensitively),
/// with its members as stored.
pub fn find_by_address(conn: &mut Connection, addr: &str) -> std::io::Result<Option<Group>> {
    let flat = conn.hgetall(GROUPS_KEY.as_bytes())?;
    let mut matches = rows(&flat).filter(|row| {
        row["address"]
            .as_str()
            .is_some_and(|a| a.trim().eq_ignore_ascii_case(addr.trim()))
    });
    let Some(row) = matches.next() else {
        return Ok(None);
    };
    if matches.next().is_some() {
        return Err(std::io::Error::new(
            std::io::ErrorKind::InvalidData,
            "multiple email groups claim the same address",
        ));
    }
    let Some(id) = row.get("id").and_then(|x| x.as_i64()) else {
        return Ok(None);
    };
    let mut members: Vec<String> = conn
        .smembers(members_key(id).as_bytes())?
        .into_iter()
        .filter_map(|m| String::from_utf8(m).ok())
        .collect();
    members.sort();
    Ok(Some(Group {
        id,
        address: addr.to_string(),
        members,
        shared: shared_in(&row),
    }))
}

/// The addresses of every group `member` belongs to (member compared ASCII
/// case-insensitively), sorted.
pub fn addresses_with_member(conn: &mut Connection, member: &str) -> std::io::Result<Vec<String>> {
    let flat = conn.hgetall(GROUPS_KEY.as_bytes())?;
    let mut addresses = std::collections::BTreeMap::new();
    for row in rows(&flat) {
        let (Some(id), Some(address)) = (
            row.get("id").and_then(|x| x.as_i64()),
            row.get("address").and_then(|a| a.as_str()),
        ) else {
            continue;
        };
        let key = address.trim().to_ascii_lowercase();
        addresses
            .entry(key)
            .and_modify(|entry| *entry = None)
            .or_insert_with(|| Some((id, address.trim().to_owned())));
    }
    let mut out = Vec::new();
    for (id, address) in addresses.into_values().flatten() {
        let members = conn.smembers(members_key(id).as_bytes())?;
        if members
            .iter()
            .any(|m| std::str::from_utf8(m).is_ok_and(|m| m.trim().eq_ignore_ascii_case(member)))
        {
            out.push(address);
        }
    }
    out.sort();
    Ok(out)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn put(conn: &mut Connection, id: i64, address: &str, members: &[&str]) {
        let row = serde_json::json!({ "id": id, "address": address, "name": "g" });
        let row = serde_json::to_vec(&row).unwrap();
        conn.hset(
            GROUPS_KEY.as_bytes(),
            &[(id.to_string().as_bytes(), row.as_slice())],
        )
        .unwrap();
        let refs: Vec<&[u8]> = members.iter().map(|m| m.as_bytes()).collect();
        if !refs.is_empty() {
            conn.sadd(members_key(id).as_bytes(), &refs).unwrap();
        }
    }

    #[test]
    fn duplicate_directory_addresses_cannot_route_or_grant_a_sender() {
        let mut c = Connection::connect("mem://duplicate-live-directory-address").unwrap();
        put(&mut c, 1, "support@example.test", &["alice@example.test"]);
        put(&mut c, 2, " Support@example.TEST ", &["bob@example.test"]);
        put(&mut c, 3, "other@example.test", &["alice@example.test"]);
        assert_eq!(
            find_by_address(&mut c, "support@example.test")
                .unwrap_err()
                .kind(),
            std::io::ErrorKind::InvalidData
        );
        assert_eq!(
            addresses_with_member(&mut c, "alice@example.test").unwrap(),
            ["other@example.test"]
        );
        assert!(
            addresses_with_member(&mut c, "bob@example.test")
                .unwrap()
                .is_empty()
        );
        assert_eq!(list(&mut c).unwrap().len(), 3);
    }

    #[test]
    fn lists_the_groups_a_member_belongs_to() {
        let mut conn = Connection::connect("mem://email-groups-member").unwrap();
        put(&mut conn, 1, "all@x.test", &["a@x.test", "b@x.test"]);
        put(&mut conn, 2, "ops@x.test", &["A@X.test"]);
        put(&mut conn, 3, "sales@x.test", &["b@x.test"]);
        assert_eq!(
            addresses_with_member(&mut conn, "a@x.test").unwrap(),
            vec!["all@x.test", "ops@x.test"]
        );
        assert!(
            addresses_with_member(&mut conn, "c@x.test")
                .unwrap()
                .is_empty()
        );
    }

    #[test]
    fn finds_a_group_by_address_with_its_members() {
        let mut conn = Connection::connect("mem://email-groups-find").unwrap();
        put(
            &mut conn,
            1,
            "team@example.test",
            &["b@example.test", "a@example.test"],
        );
        put(&mut conn, 2, "other@example.test", &["c@example.test"]);
        let g = find_by_address(&mut conn, "TEAM@example.test")
            .unwrap()
            .unwrap();
        assert_eq!(g.id, 1);
        assert_eq!(g.members, ["a@example.test", "b@example.test"]);
    }

    #[test]
    fn a_team_member_is_a_member_of_a_shared_group_now() {
        let mut conn = Connection::connect("mem://email-groups-team").unwrap();
        put(&mut conn, 1, "team@x.test", &["a@x.test"]);
        assert!(!is_team_member(&mut conn, 1, "a@x.test").unwrap());
        assert!(set_shared(&mut conn, 1, true).unwrap());
        assert!(is_team_member(&mut conn, 1, "A@x.test").unwrap());
        assert!(!is_team_member(&mut conn, 1, "b@x.test").unwrap());
        assert!(
            find_by_address(&mut conn, "team@x.test")
                .unwrap()
                .unwrap()
                .shared
        );
        conn.srem(members_key(1).as_bytes(), &[b"a@x.test".as_slice()])
            .unwrap();
        assert!(!is_team_member(&mut conn, 1, "a@x.test").unwrap());
        assert!(!set_shared(&mut conn, 9, true).unwrap());
    }

    #[test]
    fn a_misfiled_group_cannot_route_to_another_groups_members() {
        let mut conn = Connection::connect("mem://email-groups-misfiled").unwrap();
        put(&mut conn, 2, "real@x.test", &["member@x.test"]);
        let bad = br#"{"id":2,"address":"wrong@x.test","shared":true}"#;
        conn.hset(GROUPS_KEY.as_bytes(), &[(b"1", bad.as_slice())])
            .unwrap();
        assert!(
            find_by_address(&mut conn, "wrong@x.test")
                .unwrap()
                .is_none()
        );
        assert_eq!(
            addresses_with_member(&mut conn, "member@x.test").unwrap(),
            ["real@x.test"]
        );
        conn.hset(GROUPS_KEY.as_bytes(), &[(b"02", bad.as_slice())])
            .unwrap();
        assert_eq!(list(&mut conn).unwrap().len(), 1);
        assert!(!is_shared(&mut conn, 1).unwrap());
        assert!(!set_shared(&mut conn, 1, false).unwrap());
        assert!(!add_member(&mut conn, 1, "unassigned@x.test").unwrap());
        assert!(!add_member(&mut conn, 3, "unassigned@x.test").unwrap());
        assert_eq!(
            conn.exists(&[members_key(1).as_bytes(), members_key(3).as_bytes()])
                .unwrap(),
            0
        );
        assert!(add_member(&mut conn, 2, "second@x.test").unwrap());
        assert_eq!(
            conn.hget(GROUPS_KEY.as_bytes(), b"1").unwrap().unwrap(),
            bad
        );
    }

    #[test]
    fn an_address_that_is_no_group_finds_nothing() {
        let mut conn = Connection::connect("mem://email-groups-miss").unwrap();
        put(&mut conn, 1, "team@example.test", &["a@example.test"]);
        assert_eq!(
            find_by_address(&mut conn, "nobody@example.test").unwrap(),
            None
        );
    }
}
