//! Bidirectional sync round-trip: two live fastcore instances over real
//! HTTP. Validates the whole `mailrs-core-sync` path + the contract
//! routes (list_accounts / list_conversations / list_thread_messages /
//! deliver_message / add_account / aliases) end to end, plus the
//! idempotency guard (re-running sync must not duplicate).
//!
//! Both cores are kevy here (in-memory) so the test needs no docker; the
//! sync tool is backend-blind, so a kevy↔kevy round-trip exercises every
//! line the kevy↔pg switch does except the PG store internals (covered
//! by the PG smoke suite).

use std::sync::Arc;

use kevy_embedded::{Config, Store};
use mailrs_core_api::client::Client;
use mailrs_core_api::method::admin::AddAccountRequest;
use mailrs_core_api::method::thread::DeliverMessageRequest;
use mailrs_core_sync::{SyncOpts, sync};
use mailrs_fastcore::FastcoreState;
use mailrs_mailbox_kevy::KevyMailboxStore;

/// Spawn an in-memory fastcore on an ephemeral port; return its base URL.
async fn spawn_core() -> String {
    let store = Arc::new(Store::open(Config::default()).unwrap());
    let state = Arc::new(FastcoreState::new(KevyMailboxStore::new(store)));
    let router = mailrs_fastcore::build_router(state);
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let addr = listener.local_addr().unwrap();
    tokio::spawn(async move {
        axum::serve(listener, router).await.unwrap();
    });
    format!("http://{addr}")
}

fn client(base: &str) -> Client {
    // fastcore's build_router has no auth layer — any secret works.
    Client::new(base.to_string(), String::new())
}

/// Seed a core with one account and `n_threads` × `n_msgs` messages.
async fn seed(c: &Client, user: &str, n_threads: usize, n_msgs: usize) {
    c.add_account(&AddAccountRequest {
        address: user.to_string(),
        display_name: "Seed User".into(),
        password: "seed-pw".into(),
        password_hash: None,
    })
    .await
    .unwrap();

    let mut uid = 1u32;
    for t in 0..n_threads {
        let thread_id = format!("thread-{t}@test");
        for m in 0..n_msgs {
            let message_id = format!("msg-{t}-{m}@test");
            let ts = 1_700_000_000i64 + (t * 100 + m) as i64;
            let wire = serde_json::json!({
                "id": 0,
                "mailbox_id": 0,
                "uid": uid,
                "blob_ref": format!("{ts}.M{uid}.host"),
                "sender": "someone@remote.test",
                "recipients": user,
                "subject": format!("Thread {t}"),
                "date": ts,
                "internal_date": ts,
                "size": 100,
                "flags": 0,
                "message_id": message_id,
                "in_reply_to": if m == 0 { String::new() } else { format!("msg-{t}-{}@test", m - 1) },
                "thread_id": thread_id,
                "modseq": 0,
                "user_address": user,
            });
            let req = DeliverMessageRequest {
                message_id: message_id.clone(),
                subject: format!("Thread {t}"),
                senders_csv: "someone@remote.test".into(),
                latest_date: ts,
                latest_preview: String::new(),
                category: "inbox".into(),
                unread: true,
                uid,
                payload_wire_json: wire.to_string(),
                section_facts: None,
            };
            c.deliver_message(user, &thread_id, &req).await.unwrap();
            uid += 1;
        }
    }
}

/// The full set of (thread_id, message_id) a core holds for `user`,
/// enumerated over the contract exactly like sync reads.
async fn snapshot(c: &Client, user: &str) -> std::collections::BTreeSet<String> {
    use mailrs_core_api::method::conversation::ListConversationsRequest;
    use mailrs_core_api::types::ConversationFilter;
    let mut out = std::collections::BTreeSet::new();
    for archived in [false, true] {
        let req = ListConversationsRequest {
            filter: ConversationFilter {
                limit: 500,
                archived,
                ..Default::default()
            },
        };
        let page = c.list_conversations(user, &req).await.unwrap();
        for s in &page.items {
            let msgs = c.list_thread_messages(user, &s.thread_id).await.unwrap();
            for m in &msgs.items {
                out.insert(format!("{}::{}", s.thread_id, m.message_id));
            }
        }
    }
    out
}

#[tokio::test]
async fn sync_mirrors_and_is_idempotent() {
    let base_a = spawn_core().await;
    let base_b = spawn_core().await;
    let (a, b) = (client(&base_a), client(&base_b));
    let user = "user@test";

    seed(&a, user, 3, 2).await;
    let snap_a = snapshot(&a, user).await;
    assert_eq!(snap_a.len(), 6, "seed should have 3 threads × 2 messages");

    // A → B: B must mirror A
    let r1 = sync(&a, &b, &SyncOpts::default()).await.unwrap();
    assert_eq!(r1.accounts, 1);
    assert_eq!(r1.messages_delivered, 6);
    assert_eq!(r1.messages_skipped_dupe, 0);
    assert_eq!(snapshot(&b, user).await, snap_a, "B mirrors A after sync");

    // A → B again: stable, no duplicates (guards kevy's non-idempotent
    // thread counters — everything is skipped as already present)
    let r2 = sync(&a, &b, &SyncOpts::default()).await.unwrap();
    assert_eq!(r2.messages_delivered, 0, "re-run delivers nothing new");
    assert_eq!(r2.messages_skipped_dupe, 6, "re-run skips all as dupes");
    assert_eq!(snapshot(&b, user).await, snap_a, "B unchanged on re-run");

    // B → A reverse: A already has everything, so it's a stable no-op
    let r3 = sync(&b, &a, &SyncOpts::default()).await.unwrap();
    assert_eq!(
        r3.messages_delivered, 0,
        "reverse into full A delivers nothing"
    );
    assert_eq!(
        snapshot(&a, user).await,
        snap_a,
        "A unchanged after reverse"
    );
}

/// Deliver two distinct messages that share a Message-ID (real mail has
/// duplicate + empty Message-IDs — one real migration hit 7 dup groups
/// + 1 empty). The sync must dedup on blob_ref (the physically-unique
/// key), NOT message_id: both must cross once, and a re-run must deliver
/// zero. A message_id-keyed set collapsed these and re-delivered them.
#[tokio::test]
async fn sync_dedupes_on_blob_ref_not_message_id() {
    let base_a = spawn_core().await;
    let base_b = spawn_core().await;
    let (a, b) = (client(&base_a), client(&base_b));
    let user = "dup@test";
    let thread = "dup-thread@test";

    a.add_account(&AddAccountRequest {
        address: user.into(),
        display_name: "Dup".into(),
        password: "pw".into(),
        password_hash: None,
    })
    .await
    .unwrap();

    // two messages, SAME message_id (""/shared), DISTINCT blob_ref
    for (i, mid) in ["", "shared@id"].iter().enumerate() {
        let uid = (i + 1) as u32;
        let ts = 1_700_000_000i64 + i as i64;
        let wire = serde_json::json!({
            "id": 0, "mailbox_id": 0, "uid": uid,
            "blob_ref": format!("{ts}.M{uid}.uniq"),
            "sender": "x@remote.test", "recipients": user, "subject": "Dup",
            "date": ts, "internal_date": ts, "size": 10, "flags": 0,
            "message_id": mid, "in_reply_to": "", "thread_id": thread,
            "modseq": 0, "user_address": user,
        });
        a.deliver_message(
            user,
            thread,
            &DeliverMessageRequest {
                message_id: mid.to_string(),
                subject: "Dup".into(),
                senders_csv: "x@remote.test".into(),
                latest_date: ts,
                latest_preview: String::new(),
                category: "inbox".into(),
                unread: true,
                uid,
                payload_wire_json: wire.to_string(),
                section_facts: None,
            },
        )
        .await
        .unwrap();
    }

    // both cross (blob_ref-keyed), even sharing a message_id
    let r1 = sync(&a, &b, &SyncOpts::default()).await.unwrap();
    assert_eq!(r1.messages_delivered, 2, "both distinct blobs cross");
    let msgs = b.list_thread_messages(user, thread).await.unwrap();
    assert_eq!(msgs.items.len(), 2, "B holds both messages");

    // re-run: zero re-delivery (a message_id-keyed set re-delivered these)
    let r2 = sync(&a, &b, &SyncOpts::default()).await.unwrap();
    assert_eq!(
        r2.messages_delivered, 0,
        "re-run must deliver nothing despite shared/empty message_id"
    );
    assert_eq!(r2.messages_skipped_dupe, 2, "both skipped by blob_ref");
}

/// Only an argon2 hash crosses. An account with no usable password on the
/// source (an empty hash, which is what clearing leaves, or a value stored
/// in clear) arrives with an empty one: not with the placeholder it was
/// created with, and not with text the destination would compare.
#[tokio::test]
async fn only_an_argon2_hash_crosses() {
    use mailrs_core_api::method::admin::SetPasswordRequest;
    let (a, b) = (client(&spawn_core().await), client(&spawn_core().await));
    for (user, stored) in [
        ("hashed@test", None),
        ("blank@test", Some("")),
        ("clear@test", Some("clear-text-1")),
    ] {
        a.add_account(&AddAccountRequest {
            address: user.into(),
            display_name: String::new(),
            password: "a-real-password-1".into(),
            password_hash: None,
        })
        .await
        .unwrap();
        if let Some(stored) = stored {
            a.set_account_password(
                user,
                &SetPasswordRequest {
                    password_hash: stored.into(),
                },
            )
            .await
            .unwrap();
        }
    }
    sync(&a, &b, &SyncOpts::default()).await.unwrap();
    let hash = |c: Client, user: &'static str| async move {
        c.get_account_with_hash(user)
            .await
            .unwrap()
            .password_hash
            .unwrap_or_default()
    };
    let source = hash(a.clone(), "hashed@test").await;
    assert!(source.starts_with("$argon2"), "{source}");
    assert_eq!(hash(b.clone(), "hashed@test").await, source);
    assert_eq!(hash(b.clone(), "blank@test").await, "");
    assert_eq!(hash(b.clone(), "clear@test").await, "");
}

#[tokio::test]
async fn an_existing_address_with_another_identity_keeps_its_password_and_mail() {
    let (a, b) = (client(&spawn_core().await), client(&spawn_core().await));
    let address = "same@example.test";
    seed(&a, address, 1, 1).await;
    seed(&b, address, 0, 0).await;
    let before = b.get_account_with_hash(address).await.unwrap();
    let source = a.get_account_with_hash(address).await.unwrap();
    assert_ne!(source.public.identity, before.public.identity);
    for dry_run in [true, false] {
        assert!(matches!(
            sync(
                &a,
                &b,
                &SyncOpts {
                    dry_run,
                    ..Default::default()
                }
            )
            .await,
            Err(mailrs_core_api::error::CoreApiError::Conflict(_))
        ));
    }
    let direct = mailrs_core_api::method::admin::ImportAccount {
        active: true,
        address: address.into(),
        identity: source.public.identity.unwrap(),
        display_name: source.public.display_name,
        password_hash: source.password_hash.unwrap(),
    };
    assert!(matches!(
        b.import_account(&direct).await,
        Err(mailrs_core_api::error::CoreApiError::Conflict(_))
    ));
    let after = b.get_account_with_hash(address).await.unwrap();
    assert_eq!(after.password_hash, before.password_hash);
    assert_eq!(after.public.identity, before.public.identity);
    assert!(
        b.list_thread_messages(address, "thread-0@test")
            .await
            .unwrap()
            .items
            .is_empty()
    );
}

#[tokio::test]
async fn copying_a_disabled_account_preserves_its_sign_in_status_on_every_run() {
    use mailrs_core_api::method::admin::{AccountIdentity, ImportAccount};
    let (src, dst) = (client(&spawn_core().await), client(&spawn_core().await));
    let mut req = ImportAccount {
        active: false,
        identity: AccountIdentity::generate(),
        address: "inactive@example.test".into(),
        display_name: "Disabled".into(),
        password_hash: String::new(),
    };
    src.import_account(&req).await.unwrap();
    for _ in 0..2 {
        sync(&src, &dst, &SyncOpts::default()).await.unwrap();
        let actual = dst.login_principal(&req.address).await.unwrap();
        assert!(!actual.active);
        assert_eq!(actual.identity, Some(req.identity));
    }
    req.active = true;
    assert!(matches!(
        dst.import_account(&req).await,
        Err(mailrs_core_api::error::CoreApiError::Conflict(_))
    ));
    assert!(!dst.login_principal(&req.address).await.unwrap().active);
}

#[tokio::test]
async fn a_destination_alias_conflict_stops_the_copy_before_account_changes() {
    let (src, dst) = (client(&spawn_core().await), client(&spawn_core().await));
    let source = "employee@example.test";
    seed(&src, "center@example.test", 0, 0).await;
    src.upsert_local_alias(source, "center@example.test")
        .await
        .unwrap();
    dst.upsert_local_alias(source, "prior@example.test")
        .await
        .unwrap();
    for dry_run in [true, false] {
        assert!(matches!(
            sync(
                &src,
                &dst,
                &SyncOpts {
                    dry_run,
                    ..Default::default()
                }
            )
            .await,
            Err(mailrs_core_api::error::CoreApiError::Conflict(_))
        ));
        assert!(dst.list_accounts().await.unwrap().items.is_empty());
        assert_eq!(
            dst.migration_aliases().await.unwrap().aliases[0].target,
            "prior@example.test"
        );
    }
    dst.delete_local_alias(source).await.unwrap();
    dst.upsert_local_alias("extra@example.test", "prior@example.test")
        .await
        .unwrap();
    for _ in 0..2 {
        let r = sync(&src, &dst, &SyncOpts::default()).await.unwrap();
        assert_eq!((r.aliases, r.aliases_only_on_dst), (1, 1));
        assert_eq!(dst.migration_aliases().await.unwrap().aliases.len(), 2);
    }
}
