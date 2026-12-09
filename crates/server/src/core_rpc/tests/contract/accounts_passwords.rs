//! Account passwords on both cores: cleared by an administrator, and set
//! from a ready hash at creation.

use mailrs_core_api::method::admin::{AddAccountRequest, SetPasswordRequest};

use super::accounts::MINTED;
use super::harness::{Cores, Diffs};
use super::{BOB, DOMAIN};

/// Clearing empties the hash and records who did it; setting a password
/// afterwards removes the record. An unknown account is 404 on both.
pub(super) async fn cleared(c: &Cores, d: &mut Diffs) {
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
pub(super) async fn created_with_a_hash(c: &Cores, d: &mut Diffs) {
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
