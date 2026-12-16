//! Sender identities on both cores: groups, aliases and administrator grants.

use mailrs_core_api::method::admin::SendAsList;

use super::harness::{Cores, Diffs};
use super::{ALICE, DOMAIN};

/// What ALICE may send as, with `alias` pointing at her and `group` holding
/// her: both cores must count the group, keep inbound aliases and catch-alls
/// out, and add what an administrator granted.
pub(super) async fn send_as(c: &Cores, d: &mut Diffs, alias: &str, group: &str) {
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
