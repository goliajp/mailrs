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

pub fn all_groups(conn: &mut Connection) -> KevyResult<Vec<GroupWire>> {
    let flat = conn.hgetall(GROUPS_KEY.as_bytes())?;
    Ok(flat
        .into_iter()
        .skip(1)
        .step_by(2)
        .filter_map(|v| parse_group(&v))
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
    /// An account's effective permissions: `own` (`None` when the account
    /// has none of its own) plus what its groups grant. `is_super` comes
    /// only from `own`. `None` when there is neither: not an account and in
    /// no group, which the route answers 404.
    pub fn grant_to(
        self,
        own: Option<EffectivePermissionsResponse>,
        address: &str,
    ) -> Option<EffectivePermissionsResponse> {
        if own.is_none() && self.groups.is_empty() {
            return None;
        }
        let mut perms = own.unwrap_or_else(|| EffectivePermissionsResponse {
            address: address.to_string(),
            permissions: Vec::new(),
            groups: Vec::new(),
            is_super: false,
            send_as: Vec::new(),
            masks: Vec::new(),
        });
        perms.permissions.extend(self.permissions);
        perms.permissions.sort();
        perms.permissions.dedup();
        for g in self.groups {
            if !perms.groups.iter().any(|have| have.id == g.id) {
                perms.groups.push(g);
            }
        }
        Some(perms)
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
    let row = conn.hget(GROUPS_KEY.as_bytes(), id.to_string().as_bytes())?;
    if row
        .as_deref()
        .and_then(parse_group)
        .is_some_and(|g| g.is_builtin)
    {
        return Ok(false);
    }
    conn.hdel(GROUPS_KEY.as_bytes(), &[id.to_string().as_bytes()])?;
    conn.del(&[permissions_key(id).as_bytes(), members_key(id).as_bytes()])?;
    Ok(true)
}

/// Replace a group's permissions.
pub fn set_permissions(conn: &mut Connection, id: i64, permissions: &[String]) -> KevyResult<()> {
    let key = permissions_key(id);
    let members: Vec<&[u8]> = permissions.iter().map(|s| s.as_bytes()).collect();
    super::replace_set(conn, key.as_bytes(), &members)
}

pub fn add_member(conn: &mut Connection, id: i64, address: &str) -> KevyResult<()> {
    conn.sadd(
        members_key(id).as_bytes(),
        &[address.trim().to_ascii_lowercase().as_bytes()],
    )?;
    Ok(())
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
mod tests {
    use super::*;

    #[test]
    fn group_keys_keep_their_prod_spelling() {
        assert_eq!(GROUPS_KEY, "admin:groups");
        assert_eq!(GROUPS_COUNTER, "admin:groups:counter");
        assert_eq!(permissions_key(9), "admin:groups:9:permissions");
        assert_eq!(members_key(9), "admin:groups:9:members");
    }

    fn group(conn: &mut Connection, id: i64, perms: &[&str], members: &[&str]) {
        let row = serde_json::json!({ "id": id, "name": format!("g{id}") }).to_string();
        conn.hset(
            GROUPS_KEY.as_bytes(),
            &[(id.to_string().as_bytes(), row.as_bytes())],
        )
        .unwrap();
        let p: Vec<&[u8]> = perms.iter().map(|s| s.as_bytes()).collect();
        conn.sadd(permissions_key(id).as_bytes(), &p).unwrap();
        let m: Vec<&[u8]> = members.iter().map(|s| s.as_bytes()).collect();
        conn.sadd(members_key(id).as_bytes(), &m).unwrap();
    }

    #[tokio::test]
    async fn a_restored_counter_cannot_publish_an_existing_group_or_orphaned_grants() {
        restored_counter(Connection::connect("mem://sidestate-group-restored-counter").unwrap());
        let (_server, url) = mailrs_test_docker::kevy::kevy_server().await;
        restored_counter(Connection::connect(&url).unwrap());
    }

    fn restored_counter(mut conn: Connection) {
        group(&mut conn, 1, &["mail.send"], &["alice@example.test"]);
        conn.sadd(members_key(2).as_bytes(), &[b"bob@example.test"])
            .unwrap();
        conn.sadd(permissions_key(3).as_bytes(), &[b"mail.read"])
            .unwrap();
        for _ in 1..=3 {
            assert!(create(&mut conn, "new", "", 0).is_err());
        }
        assert_eq!(all_groups(&mut conn).unwrap()[0].name, "g1");
        assert!(
            membership(&mut conn, "bob@example.test")
                .unwrap()
                .groups
                .is_empty()
        );
        let fresh = create(&mut conn, "new", "", 0).unwrap();
        assert_eq!(fresh["id"], 4);
        assert!(group_permissions(&mut conn, 4).unwrap().is_empty());
        assert!(group_members(&mut conn, 4).unwrap().is_empty());
    }

    #[test]
    fn membership_is_the_union_over_the_groups_holding_the_address() {
        let mut conn = Connection::connect("mem://sidestate-permission-groups").unwrap();
        group(
            &mut conn,
            1,
            &["admin.domains", "mail.send"],
            &["a@x", "b@x"],
        );
        group(&mut conn, 2, &["admin.queue", "mail.send"], &["a@x"]);
        group(&mut conn, 3, &["admin.accounts"], &["b@x"]);

        let a = membership(&mut conn, "a@x").unwrap();
        assert_eq!(a.groups.iter().map(|g| g.id).collect::<Vec<_>>(), [1, 2]);
        assert_eq!(a.permissions, ["admin.domains", "admin.queue", "mail.send"]);

        let none = membership(&mut conn, "c@x").unwrap();
        assert!(none.groups.is_empty() && none.permissions.is_empty());
    }

    #[test]
    fn a_member_matches_whatever_case_either_side_uses() {
        let mut conn = Connection::connect("mem://sidestate-permission-groups-case").unwrap();
        group(&mut conn, 1, &["admin.domains"], &["Ops@X.test"]);
        let m = membership(&mut conn, "ops@x.test").unwrap();
        assert_eq!(m.permissions, ["admin.domains"]);
        assert_eq!(membership(&mut conn, "OPS@x.TEST").unwrap().groups.len(), 1);
        assert!(
            membership(&mut conn, "other@x.test")
                .unwrap()
                .groups
                .is_empty()
        );
    }

    #[test]
    fn replacing_permissions_on_a_sharded_store_updates_the_serving_shard() {
        let store =
            kevy_embedded::Store::open(kevy_embedded::Config::default().with_shards(4)).unwrap();
        let mut conn = Connection::Embedded(Box::new(store));
        for id in 0..16 {
            set_permissions(&mut conn, id, &["mail.send".into()]).unwrap();
            set_permissions(&mut conn, id, &["mail.read".into()]).unwrap();
            assert_eq!(group_permissions(&mut conn, id).unwrap(), ["mail.read"]);
            set_permissions(&mut conn, id, &[]).unwrap();
            assert!(group_permissions(&mut conn, id).unwrap().is_empty());
        }
    }

    #[test]
    fn revocation_removes_current_and_legacy_spellings() {
        let mut conn = Connection::connect("mem://sidestate-permission-group-revocation").unwrap();
        group(
            &mut conn,
            1,
            &["mail.read"],
            &["Ops@X.test", "other@x.test"],
        );
        add_member(&mut conn, 1, " OPS@X.TEST ").unwrap();
        remove_member(&mut conn, 1, "ops@x.test").unwrap();
        assert!(
            membership(&mut conn, "ops@x.test")
                .unwrap()
                .groups
                .is_empty()
        );
        assert_eq!(group_members(&mut conn, 1).unwrap(), ["other@x.test"]);
    }

    fn wire(id: i64) -> GroupWire {
        GroupWire {
            id,
            name: format!("g{id}"),
            domain: None,
            description: String::new(),
            is_builtin: false,
            created_at: 0,
        }
    }

    fn own(perms: &[&str], is_super: bool) -> EffectivePermissionsResponse {
        EffectivePermissionsResponse {
            address: "a@x.test".into(),
            permissions: perms.iter().map(|p| p.to_string()).collect(),
            groups: Vec::new(),
            is_super,
            send_as: Vec::new(),
            masks: Vec::new(),
        }
    }

    #[test]
    fn groups_add_their_permissions_to_the_accounts_own() {
        let m = Membership {
            groups: vec![wire(1)],
            permissions: vec!["admin.accounts".into(), "mail.read".into()],
        };
        let p = m
            .grant_to(Some(own(&["mail.read"], false)), "a@x.test")
            .expect("an account");
        assert_eq!(p.permissions, ["admin.accounts", "mail.read"]);
        assert_eq!(p.groups.len(), 1);
        assert!(!p.is_super, "no group makes an account super");
    }

    #[test]
    fn a_group_member_without_an_account_is_still_answered() {
        let m = Membership {
            groups: vec![wire(1)],
            permissions: vec!["admin.accounts".into()],
        };
        let p = m.grant_to(None, "a@x.test").expect("held by a group");
        assert_eq!(p.address, "a@x.test");
        assert_eq!(p.permissions, ["admin.accounts"]);
    }

    #[test]
    fn neither_an_account_nor_a_member_is_nobody() {
        assert!(Membership::default().grant_to(None, "a@x.test").is_none());
        let p = Membership::default()
            .grant_to(Some(own(&[], true)), "a@x.test")
            .expect("an account");
        assert!(p.is_super, "an account's own super survives");
    }
}
