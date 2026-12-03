//! Accounts, domains, aliases, permissions: the admin surface webapi and the
//! receiver call.

use mailrs_core_api::method::admin::{
    AddAccountRequest, SendAsList, SetPasswordRequest, SetQuotaRequest, UpdateAccountRequest,
    UpdateRecoveryEmailRequest,
};

use super::harness::{Cores, Diffs, FASTCORE_KEVY, PG_CORE_KEVY};
use super::{ALICE, BOB, DOMAIN};

/// Ids and times each store mints for itself.
const MINTED: &[&str] = &[
    "id",
    "created_at",
    "updated_at",
    "principal_id",
    "mailbox_id",
];

pub(super) async fn seed(c: &Cores, d: &mut Diffs) {
    d.both(
        "add_domain",
        c.fastcore.add_domain(DOMAIN).await,
        c.pg_core.add_domain(DOMAIN).await,
        &[],
    );
    for (address, name) in [(ALICE, "Alice"), (BOB, "Bob")] {
        let req = AddAccountRequest {
            address: address.into(),
            display_name: name.into(),
            password: "pw".into(),
            password_hash: None,
        };
        d.both(
            "add_account",
            c.fastcore.add_account(&req).await,
            c.pg_core.add_account(&req).await,
            &[],
        );
    }
}

pub(super) async fn run(c: &Cores, d: &mut Diffs) {
    let (fc, pg) = (&c.fastcore, &c.pg_core);

    d.both(
        "list_domains",
        fc.list_domains().await,
        pg.list_domains().await,
        MINTED,
    );

    for core in [fc, pg] {
        let identity = core
            .ensure_account_identity(ALICE)
            .await
            .expect("existing mailbox");
        let source = core.get_account_with_hash(ALICE).await.unwrap();
        let import = mailrs_core_api::method::admin::ImportAccount {
            active: true,
            address: ALICE.into(),
            identity,
            display_name: source.public.display_name,
            password_hash: source.password_hash.unwrap(),
        };
        core.import_account(&import)
            .await
            .expect("repeat import of one identity");
        for address in [BOB, "new-identity-collision@example.test"] {
            let collision = mailrs_core_api::method::admin::ImportAccount {
                active: true,
                address: address.into(),
                identity,
                display_name: String::new(),
                password_hash: String::new(),
            };
            assert!(matches!(
                core.import_account(&collision).await,
                Err(mailrs_core_api::error::CoreApiError::Conflict(_))
            ));
        }
        assert_eq!(
            core.login_principal(ALICE).await.unwrap().identity,
            Some(identity)
        );
    }

    let req = UpdateAccountRequest {
        display_name: "Alice A.".into(),
    };
    d.both(
        "update_account",
        fc.update_account(ALICE, &req).await,
        pg.update_account(ALICE, &req).await,
        &[],
    );
    let req = SetQuotaRequest {
        quota_bytes: 1 << 30,
    };
    d.both(
        "set_quota",
        fc.set_quota(ALICE, &req).await,
        pg.set_quota(ALICE, &req).await,
        &[],
    );
    d.both(
        "get_quota",
        fc.get_quota(ALICE).await,
        pg.get_quota(ALICE).await,
        &[],
    );
    for core in [fc, pg] {
        assert_eq!(core.get_quota(ALICE).await.unwrap().quota_bytes, 1 << 30);
    }
    let missing = "unused-quota@example.test";
    for (core, url) in [(fc, FASTCORE_KEVY), (pg, PG_CORE_KEVY)] {
        let err = core.set_quota(missing, &req).await.unwrap_err();
        assert_eq!(err.status_code(), 404);
        let mut db = kevy_client::Connection::connect(url).unwrap();
        let key = mailrs_core_sidestate::keys::quota::limit_key(missing);
        assert_eq!(db.get(key.as_bytes()).unwrap(), None);
    }
    let req = UpdateRecoveryEmailRequest {
        recovery_email: "alice@elsewhere.test".into(),
    };
    d.both(
        "set_recovery_email",
        fc.set_recovery_email(ALICE, &req).await,
        pg.set_recovery_email(ALICE, &req).await,
        &[],
    );
    let profile = mailrs_core_api::method::admin::AccountProfilePatch {
        display_name: Some("Alice Updated".into()),
        recovery_email: Some("updated@example.test".into()),
    };
    d.both(
        "set_account_profile",
        fc.set_account_profile(ALICE, &profile).await,
        pg.set_account_profile(ALICE, &profile).await,
        &[],
    );
    for core in [fc, pg] {
        let row = core.get_account_with_hash(ALICE).await.unwrap().public;
        assert_eq!(row.display_name, "Alice Updated");
        assert_eq!(row.recovery_email.as_deref(), Some("updated@example.test"));
        let one = mailrs_core_api::method::admin::AccountProfilePatch {
            display_name: Some("Alice A.".into()),
            recovery_email: None,
        };
        core.set_account_profile(ALICE, &one).await.unwrap();
        let row = core.get_account_with_hash(ALICE).await.unwrap().public;
        assert_eq!(row.display_name, "Alice A.");
        assert_eq!(row.recovery_email.as_deref(), Some("updated@example.test"));
        assert_eq!(
            core.set_account_profile(missing, &one)
                .await
                .unwrap_err()
                .status_code(),
            404
        );
        core.set_recovery_email(ALICE, &req).await.unwrap();
    }
    let hash = mailrs_core::users::UserStore::hash_password("new-pw").expect("hash");
    let req = SetPasswordRequest {
        password_hash: hash,
    };
    // the core sets the hash only, and its answer says nothing was revoked
    if let Some((a, _)) = d.both(
        "set_account_password",
        fc.set_account_password(ALICE, &req).await,
        pg.set_account_password(ALICE, &req).await,
        &[],
    ) {
        assert_eq!(
            a,
            mailrs_core_api::method::admin::SetPasswordResponse::NOTHING_REVOKED
        );
    }
    d.both(
        "list_accounts",
        fc.list_accounts().await,
        pg.list_accounts().await,
        MINTED,
    );
    d.both(
        "get_account_with_hash",
        fc.get_account_with_hash(ALICE).await,
        pg.get_account_with_hash(ALICE).await,
        MINTED,
    );
    d.both(
        "effective_permissions",
        fc.effective_permissions(ALICE).await,
        pg.effective_permissions(ALICE).await,
        &[],
    );

    let source = format!("team@{DOMAIN}");
    d.both(
        "upsert_local_alias",
        fc.upsert_local_alias(&source, ALICE).await,
        pg.upsert_local_alias(&source, ALICE).await,
        &[],
    );
    d.both(
        "list_local_aliases",
        fc.list_local_aliases().await,
        pg.list_local_aliases().await,
        MINTED,
    );

    let group = format!("all@{DOMAIN}");
    for kevy in [FASTCORE_KEVY, PG_CORE_KEVY] {
        put_email_group(kevy, &group, &[ALICE, BOB]);
    }
    for address in [
        ALICE,
        source.as_str(),
        group.as_str(),
        &format!("postmaster@{DOMAIN}"),
        &format!("abuse@{DOMAIN}"),
        &format!("SRS0=abcd=TT=remote.test=someone@{DOMAIN}"),
        &format!("nobody@{DOMAIN}"),
        "someone@remote.test",
    ] {
        d.both(
            &format!("recipient_deliverable {address}"),
            fc.recipient_deliverable(address).await,
            pg.recipient_deliverable(address).await,
            &[],
        );
    }
    send_as(c, d, &source, &group).await;
    d.both(
        "delete_local_alias",
        fc.delete_local_alias(&source).await,
        pg.delete_local_alias(&source).await,
        &[],
    );
    d.both(
        "list_local_aliases after delete",
        fc.list_local_aliases().await,
        pg.list_local_aliases().await,
        MINTED,
    );
    created_with_a_hash(c, d).await;
    cleared(c, d).await;
}

/// Clearing empties the hash and records who did it; setting a password
/// afterwards removes the record. An unknown account is 404 on both.
async fn cleared(c: &Cores, d: &mut Diffs) {
    use mailrs_core_api::method::admin::ClearPasswordRequest;
    let (fc, pg) = (&c.fastcore, &c.pg_core);
    let req = ClearPasswordRequest {
        by: "root@example.test".into(),
    };
    d.both(
        "clear_account_password",
        fc.clear_account_password(BOB, &req).await,
        pg.clear_account_password(BOB, &req).await,
        &[],
    );
    if let Some((a, b)) = d.both(
        "get_account_with_hash after clear",
        fc.get_account_with_hash(BOB).await,
        pg.get_account_with_hash(BOB).await,
        &[
            "password_cleared_at",
            "created_at",
            "principal_id",
            "mailbox_id",
        ],
    ) {
        for (core, got) in [("fastcore", a), ("pg-core", b)] {
            let ok = got.password_hash.as_deref() == Some("")
                && got.public.password_cleared_at.is_some()
                && got.public.password_cleared_by.as_deref() == Some("root@example.test");
            if !ok {
                d.0.push(format!("{core} after clear: {:?}", got.public));
            }
        }
    }
    d.both(
        "clear_account_password unknown",
        fc.clear_account_password(&format!("nobody@{DOMAIN}"), &req)
            .await,
        pg.clear_account_password(&format!("nobody@{DOMAIN}"), &req)
            .await,
        &[],
    );
    let hash = mailrs_core::users::UserStore::hash_password("set-again").expect("hash");
    let set = SetPasswordRequest {
        password_hash: hash.clone(),
    };
    d.both(
        "set_account_password after clear",
        fc.set_account_password(BOB, &set).await,
        pg.set_account_password(BOB, &set).await,
        &[],
    );
    if let Some((a, b)) = d.both(
        "get_account_with_hash after a new password",
        fc.get_account_with_hash(BOB).await,
        pg.get_account_with_hash(BOB).await,
        MINTED,
    ) {
        for (core, got) in [("fastcore", a), ("pg-core", b)] {
            let ok = got.password_hash.as_deref() == Some(hash.as_str())
                && got.public.password_cleared_at.is_none()
                && got.public.password_cleared_by.is_none();
            if !ok {
                d.0.push(format!("{core} after a new password: {:?}", got.public));
            }
        }
    }
}

/// An account made with a ready hash keeps exactly that hash, argon2 or
/// empty; a hash that is not argon2, or no password at all, is refused.
async fn created_with_a_hash(c: &Cores, d: &mut Diffs) {
    let (fc, pg) = (&c.fastcore, &c.pg_core);
    for address in [
        "missing-domain",
        "@example.test",
        "reader@",
        "two@@example.test",
    ] {
        let req = AddAccountRequest {
            address: address.into(),
            display_name: String::new(),
            password: "pw".into(),
            password_hash: None,
        };
        for (name, client) in [("fastcore", fc), ("pg-core", pg)] {
            assert_eq!(
                client
                    .add_account(&req)
                    .await
                    .map(|_| ())
                    .map_err(|e| e.status_code()),
                Err(400),
                "{name} creating {address:?}",
            );
        }
    }
    let argon2 = mailrs_core::users::UserStore::hash_password("kept-pw").expect("hash");
    for (address, hash) in [
        (format!("kept-hash@{DOMAIN}"), argon2.as_str()),
        (format!("no-password@{DOMAIN}"), ""),
    ] {
        let req = AddAccountRequest {
            address: address.clone(),
            display_name: String::new(),
            password: String::new(),
            password_hash: Some(hash.into()),
        };
        d.both(
            "add_account with a hash",
            fc.add_account(&req).await,
            pg.add_account(&req).await,
            &[],
        );
        if let Some((a, b)) = d.both(
            "get_account_with_hash after a create with one",
            fc.get_account_with_hash(&address).await,
            pg.get_account_with_hash(&address).await,
            MINTED,
        ) {
            for (core, got) in [("fastcore", a), ("pg-core", b)] {
                let stored = got.password_hash.unwrap_or_default();
                if stored != hash {
                    d.0.push(format!(
                        "{core} stored {stored:?} for {address}, given {hash:?}"
                    ));
                }
            }
        }
    }
    for (address, password, hash) in [
        (format!("clear-text@{DOMAIN}"), "", Some("clear-text-1")),
        (format!("nothing@{DOMAIN}"), "", None),
    ] {
        let req = AddAccountRequest {
            address: address.clone(),
            display_name: String::new(),
            password: password.into(),
            password_hash: hash.map(str::to_string),
        };
        let (a, b) = (fc.add_account(&req).await, pg.add_account(&req).await);
        if a.is_ok() || b.is_ok() {
            d.0.push(format!(
                "add_account {address} accepted: fastcore {:?}, pg-core {:?}",
                a.is_ok(),
                b.is_ok()
            ));
        }
        d.both("add_account refused", a, b, &[]);
    }
}

/// What ALICE may send as, with `alias` pointing at her and `group` holding
/// her: both cores must count the group, keep inbound aliases and catch-alls
/// out, and add what an administrator granted.
async fn send_as(c: &Cores, d: &mut Diffs, alias: &str, group: &str) {
    let (fc, pg) = (&c.fastcore, &c.pg_core);
    let catch_all = format!("@{DOMAIN}");
    d.both(
        "upsert_local_alias catch-all",
        fc.upsert_local_alias(&catch_all, ALICE).await,
        pg.upsert_local_alias(&catch_all, ALICE).await,
        &[],
    );
    let derived = fc
        .effective_permissions(ALICE)
        .await
        .expect("fastcore perms");
    assert_eq!(
        derived.send_as,
        vec![group.to_string()],
        "only the group supplies a sender identity"
    );
    d.both(
        "effective_permissions with alias and group",
        fc.effective_permissions(ALICE).await,
        pg.effective_permissions(ALICE).await,
        &[],
    );
    let grant = SendAsList {
        send_as: vec![format!(" {alias} "), alias.to_string()],
    };
    for (label, address) in [
        ("set_send_as", ALICE),
        ("set_send_as unknown", "ghost@nowhere.test"),
    ] {
        d.both(
            label,
            fc.set_send_as(address, &grant).await,
            pg.set_send_as(address, &grant).await,
            &[],
        );
    }
    for core in [fc, pg] {
        assert!(
            core.effective_permissions(ALICE)
                .await
                .expect("granted")
                .send_as
                .contains(&alias.to_string())
        );
    }
    let bad = SendAsList {
        send_as: vec!["not-an-address".into()],
    };
    d.both(
        "set_send_as not an address",
        fc.set_send_as(ALICE, &bad).await,
        pg.set_send_as(ALICE, &bad).await,
        &[],
    );
    d.both(
        "get_send_as",
        fc.get_send_as(ALICE).await,
        pg.get_send_as(ALICE).await,
        &[],
    );
    assert_eq!(
        fc.get_send_as(ALICE).await.expect("grants").send_as,
        vec![alias.to_string()]
    );
    d.both(
        "effective_permissions with a grant",
        fc.effective_permissions(ALICE).await,
        pg.effective_permissions(ALICE).await,
        &[],
    );
    d.both(
        "set_send_as cleared",
        fc.set_send_as(ALICE, &SendAsList::default()).await,
        pg.set_send_as(ALICE, &SendAsList::default()).await,
        &[],
    );
    for core in [fc, pg] {
        assert!(
            !core
                .effective_permissions(ALICE)
                .await
                .expect("revoked")
                .send_as
                .contains(&alias.to_string())
        );
    }
    d.both(
        "delete_local_alias catch-all",
        fc.delete_local_alias(&catch_all).await,
        pg.delete_local_alias(&catch_all).await,
        &[],
    );
}

/// Last, so nothing after it needs the account.
pub(super) async fn teardown(c: &Cores, d: &mut Diffs) {
    let (fc, pg) = (&c.fastcore, &c.pg_core);
    d.both(
        "remove_account",
        fc.remove_account(BOB).await,
        pg.remove_account(BOB).await,
        &[],
    );
    d.both(
        "list_accounts after remove",
        fc.list_accounts().await,
        pg.list_accounts().await,
        MINTED,
    );
    let other = "other.test";
    d.both(
        "add_domain other",
        fc.add_domain(other).await,
        pg.add_domain(other).await,
        &[],
    );
    d.both(
        "remove_domain",
        fc.remove_domain(other).await,
        pg.remove_domain(other).await,
        &[],
    );
    d.both(
        "list_domains after remove",
        fc.list_domains().await,
        pg.list_domains().await,
        MINTED,
    );
}

/// An email group as the admin surface stores it in the network kevy, which
/// is where both cores read groups from.
fn put_email_group(kevy: &str, address: &str, members: &[&str]) {
    use mailrs_core_sidestate::families::email_groups::{GROUPS_KEY, members_key};
    let mut conn = kevy_client::Connection::connect(kevy).expect("kevy");
    let row = serde_json::json!({ "id": 1, "address": address, "name": "everyone" });
    conn.hset(
        GROUPS_KEY.as_bytes(),
        &[(b"1".as_slice(), row.to_string().as_bytes())],
    )
    .expect("group row");
    let members: Vec<&[u8]> = members.iter().map(|m| m.as_bytes()).collect();
    conn.sadd(members_key(1).as_bytes(), &members)
        .expect("group members");
}
