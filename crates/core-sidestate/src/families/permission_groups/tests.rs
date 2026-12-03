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
    assert!(add_member(&mut conn, 4, "bob@example.test").is_err());
    assert!(set_permissions(&mut conn, 4, &["mail.send".into()]).is_err());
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
    conn.hset(
        GROUPS_KEY.as_bytes(),
        &[(b"5".as_slice(), br#"{"id":2}"#.as_slice())],
    )
    .unwrap();
    assert!(
        membership(&mut conn, "bob@example.test")
            .unwrap()
            .groups
            .is_empty()
    );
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
        group(&mut conn, id, &["mail.read"], &["alice@example.test"]);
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
        denied_permissions: Vec::new(),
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
    let p = m.grant_to(own(&["mail.read"], false));
    assert_eq!(p.permissions, ["admin.accounts", "mail.read"]);
    assert_eq!(p.groups.len(), 1);
    assert!(!p.is_super, "no group makes an account super");
}

#[test]
fn merging_groups_preserves_an_accounts_own_super() {
    let p = Membership::default().grant_to(own(&[], true));
    assert!(p.is_super);
}

#[test]
fn deletion_preserves_corrupt_parents_and_their_children() {
    let mut db = Connection::connect("mem://permission-group-corrupt-delete").unwrap();
    db.sadd(members_key(7).as_bytes(), &[b"member"]).unwrap();
    db.sadd(permissions_key(7).as_bytes(), &[b"mail.read"])
        .unwrap();
    for row in [
        b"broken".as_slice(),
        br#"{"id":8}"#,
        br#"{"id":7,"is_builtin":"true"}"#,
    ] {
        db.hset(GROUPS_KEY.as_bytes(), &[(b"7", row)]).unwrap();
        assert!(delete(&mut db, 7).is_err());
        assert_eq!(
            db.hget(GROUPS_KEY.as_bytes(), b"7").unwrap().as_deref(),
            Some(row)
        );
        assert_eq!(
            db.exists(&[members_key(7).as_bytes(), permissions_key(7).as_bytes()])
                .unwrap(),
            2
        );
    }
    db.hset(
        GROUPS_KEY.as_bytes(),
        &[(b"7", br#"{"id":7,"name":"legacy"}"#)],
    )
    .unwrap();
    assert!(delete(&mut db, 7).unwrap());
    assert_eq!(
        db.exists(&[members_key(7).as_bytes(), permissions_key(7).as_bytes()])
            .unwrap(),
        0
    );
}

#[test]
fn managed_edits_can_remove_legacy_grants_without_spreading_them() {
    let mut db = Connection::connect("mem://permission-group-management").unwrap();
    group(&mut db, 4, &["admin.accounts"], &["Retired@Example.test"]);
    let restricted = vec!["admin.accounts".to_string()];
    assert_eq!(
        edit_mailbox_group(&mut db, 4, Edit::Add("new@example.test")).unwrap(),
        EditResult::Protected
    );
    assert_eq!(
        edit_mailbox_group(&mut db, 4, Edit::Remove("retired@example.test")).unwrap(),
        EditResult::Applied
    );
    assert!(group_members(&mut db, 4).unwrap().is_empty());
    assert_eq!(
        edit_mailbox_group(&mut db, 4, Edit::Permissions(&restricted)).unwrap(),
        EditResult::Applied
    );
    assert_eq!(
        edit_mailbox_group(&mut db, 4, Edit::Permissions(&[])).unwrap(),
        EditResult::Applied
    );
    assert_eq!(
        edit_mailbox_group(&mut db, 4, Edit::Permissions(&restricted)).unwrap(),
        EditResult::Protected
    );
    db.hset(
        GROUPS_KEY.as_bytes(),
        &[(b"4", br#"{"id":4,"is_builtin":true}"#)],
    )
    .unwrap();
    assert_eq!(
        edit_mailbox_group(&mut db, 4, Edit::Add("new@example.test")).unwrap(),
        EditResult::Protected
    );
    assert!(group_members(&mut db, 4).unwrap().is_empty());
}
