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
