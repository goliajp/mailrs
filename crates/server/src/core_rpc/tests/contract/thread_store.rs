//! Each core's `ThreadStore`, held to the trait's own check: the shared
//! routes are only as alike as the stores under them.

use super::harness::{self, Diffs};
use super::{ALICE, accounts, mail};

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn both_stores_keep_a_readers_conversation_state_as_the_trait_says() {
    let c = harness::start_on("mem://thread-store-fastcore", "mem://thread-store-pg-core").await;
    let mut d = Diffs::default();
    accounts::seed(&c, &mut d).await;
    mail::seed(&c, &mut d).await;
    assert!(d.0.is_empty(), "{}", d.0.join("\n\n"));
    for (core, check) in [
        (
            "fastcore",
            Box::pin(mailrs_core_routes::store::check_thread_store(
                &*c.fastcore_state,
                ALICE,
                "t-sale@shop.test",
                "nobody-has-this@nowhere.test",
            )) as std::pin::Pin<Box<dyn std::future::Future<Output = ()> + Send + '_>>,
        ),
        (
            "pg-core",
            Box::pin(mailrs_core_routes::store::check_thread_store(
                &*c.pg_core_state,
                ALICE,
                "t-sale@shop.test",
                "nobody-has-this@nowhere.test",
            )),
        ),
    ] {
        eprintln!("checking {core}");
        check.await;
    }
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn both_stores_read_a_users_messages_as_the_trait_says() {
    let c = harness::start_on(
        "mem://message-reads-fastcore",
        "mem://message-reads-pg-core",
    )
    .await;
    let mut d = Diffs::default();
    accounts::seed(&c, &mut d).await;
    mail::seed(&c, &mut d).await;
    assert!(d.0.is_empty(), "{}", d.0.join("\n\n"));
    let (own, stranger) = ("t-hello@partner.test", "nobody-has-this@nowhere.test");
    mailrs_core_routes::store::check_message_reads(&*c.fastcore_state, ALICE, own, stranger).await;
    mailrs_core_routes::store::check_message_reads(&*c.pg_core_state, ALICE, own, stranger).await;
    let mid =
        mailrs_core_routes::store::MessageReads::thread_messages(&*c.pg_core_state, ALICE, own)
            .await
            .unwrap()[0]
            .message_id
            .clone();
    mailrs_core_routes::store::check_hold_store(&*c.fastcore_state, ALICE, own, stranger, &mid)
        .await;
    mailrs_core_routes::store::check_hold_store(&*c.pg_core_state, ALICE, own, stranger, &mid)
        .await;
    mailrs_core_routes::store::check_label_store(&*c.fastcore_state, ALICE, own, stranger).await;
    mailrs_core_routes::store::check_label_store(&*c.pg_core_state, ALICE, own, stranger).await;
    {
        use mailrs_core_routes::store::LabelStore;
        let pg = &*c.pg_core_state;
        let label = pg
            .create_label(ALICE, "concurrent edits", "blue", 1)
            .await
            .unwrap();
        let (renamed, recolored) = tokio::join!(
            pg.update_label(ALICE, &label.id, Some("new name"), None),
            pg.update_label(ALICE, &label.id, None, Some("green"))
        );
        renamed.unwrap();
        recolored.unwrap();
        let saved = pg
            .labels(ALICE)
            .await
            .unwrap()
            .into_iter()
            .find(|l| l.id == label.id)
            .unwrap();
        assert_eq!(
            (saved.name.as_str(), saved.color.as_str()),
            ("new name", "green")
        );
    }
    mailrs_core_routes::store::check_account_store(&*c.fastcore_state, "check-account@example.org")
        .await;
    mailrs_core_routes::store::check_account_store(&*c.pg_core_state, "check-account@example.org")
        .await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_legacy_account_receives_one_identity_across_repeated_backfills() {
    let c = harness::start_on(
        "mem://identity-backfill-fastcore",
        "mem://identity-backfill-sql",
    )
    .await;
    let mut d = Diffs::default();
    accounts::seed(&c, &mut d).await;
    assert!(d.0.is_empty(), "{:?}", d.0);
    let mailbox = &c.fastcore_state.mailbox;
    let mut raw: serde_json::Value =
        serde_json::from_str(&mailbox.get_account_blob(ALICE).unwrap().unwrap()).unwrap();
    raw.as_object_mut().unwrap().remove("identity");
    mailbox.upsert_account(ALICE, &raw.to_string()).unwrap();
    sqlx::query("UPDATE accounts SET principal_id=NULL, mailbox_resource_id=NULL WHERE address=$1")
        .bind(ALICE)
        .execute(&c.pg_core_state.pool)
        .await
        .unwrap();

    for core in [&c.fastcore, &c.pg_core] {
        let before = core.get_account_with_hash(ALICE).await.unwrap();
        assert!(before.public.identity.is_none());
        let dry = mailrs_core_sync::backfill_identities(core, true)
            .await
            .unwrap();
        assert!(dry.contains("unmapped_before=1 assigned=0"), "{dry}");
        assert!(
            core.login_principal(ALICE)
                .await
                .unwrap()
                .identity
                .is_none()
        );
        let (a, b) = tokio::join!(
            core.ensure_account_identity(ALICE),
            core.ensure_account_identity(ALICE)
        );
        let id = a.unwrap();
        assert_eq!(b.unwrap(), id);
        let after = core.get_account_with_hash(ALICE).await.unwrap();
        assert_eq!(after.public.identity, Some(id));
        assert_eq!(after.password_hash, before.password_hash);
        assert_eq!(after.public.created_at, before.public.created_at);
        let again = mailrs_core_sync::backfill_identities(core, false)
            .await
            .unwrap();
        assert!(again.contains("unmapped_before=0 assigned=0"), "{again}");
    }
}

#[tokio::test]
async fn imports_preserve_disabled_state_and_cannot_take_aliases_or_parked_addresses() {
    use mailrs_core_api::{
        error::CoreApiError,
        method::admin::{AccountIdentity, ImportAccount},
    };
    let c = harness::start_on(
        "mem://migration-address-fastcore",
        "mem://migration-address-sql",
    )
    .await;
    let mut differences = Diffs::default();
    accounts::seed(&c, &mut differences).await;
    assert!(differences.0.is_empty());
    for core in [&c.fastcore, &c.pg_core] {
        let mut import = ImportAccount {
            active: false,
            identity: AccountIdentity::generate(),
            address: "disabled@example.test".into(),
            display_name: "Disabled".into(),
            password_hash: String::new(),
        };
        core.import_account(&import).await.unwrap();
        core.import_account(&import).await.unwrap();
        let binding = core.login_principal(&import.address).await.unwrap();
        assert!(!binding.active);
        assert_eq!(binding.identity, Some(import.identity));
        import.active = true;
        assert!(matches!(
            core.import_account(&import).await,
            Err(CoreApiError::Conflict(_))
        ));
        core.remove_account(&import.address).await.unwrap();
        import.identity = AccountIdentity::generate();
        assert!(matches!(
            core.import_account(&import).await,
            Err(CoreApiError::Conflict(_))
        ));
        import.address = "receive-only@example.test".into();
        core.upsert_local_alias(&import.address, ALICE)
            .await
            .unwrap();
        assert!(matches!(
            core.import_account(&import).await,
            Err(CoreApiError::Conflict(_))
        ));
        assert!(matches!(
            core.login_principal(&import.address).await,
            Err(CoreApiError::Forbidden)
        ));
    }
}
