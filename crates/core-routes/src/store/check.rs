//! What every [`ThreadStore`] must do, asserted against one: each
//! implementation's tests call [`check_thread_store`] with a store it has
//! seeded, so a store that drifts from the others fails where it is
//! written, not only in a comparison of whole answers.

use super::ThreadStore;

/// `user` must be in `unread_thread`, with something unread in it, and in
/// nothing called `stranger_thread`. Leaves `unread_thread` read,
/// unstarred, unpinned, in the Inbox and not snoozed.
pub async fn check_thread_store<S: ThreadStore>(
    store: &S,
    user: &str,
    unread_thread: &str,
    stranger_thread: &str,
) {
    // a conversation the reader is not in is answered, and not changed
    assert_eq!(
        store.reader_view(user, stranger_thread).await.unwrap(),
        None,
        "a stranger's conversation has no view"
    );
    for (what, member) in [
        ("mark_read", store.mark_read(user, stranger_thread).await),
        (
            "mark_unread",
            store.mark_unread(user, stranger_thread).await,
        ),
        ("star", store.set_starred(user, stranger_thread, true).await),
        ("pin", store.set_pinned(user, stranger_thread, true).await),
        (
            "archive",
            store.set_archived(user, stranger_thread, true).await,
        ),
    ] {
        assert!(!member.unwrap(), "{what} reported a stranger as a member");
    }

    let unread = |label: &str, v: Option<super::ReaderView>| -> bool {
        v.unwrap_or_else(|| panic!("{label}: the reader's conversation has no view"))
            .unread
    };
    let before = store.reader_view(user, unread_thread).await.unwrap();
    assert!(unread("seeded", before.clone()), "the seed is not unread");
    assert!(
        !before.as_ref().unwrap().participants.is_empty(),
        "a view names who is in it"
    );

    assert!(store.mark_read(user, unread_thread).await.unwrap());
    assert!(!unread(
        "after mark_read",
        store.reader_view(user, unread_thread).await.unwrap()
    ));
    assert!(store.mark_unread(user, unread_thread).await.unwrap());
    assert!(unread(
        "after mark_unread",
        store.reader_view(user, unread_thread).await.unwrap()
    ));
    for on in [true, false] {
        assert!(store.set_starred(user, unread_thread, on).await.unwrap());
        assert!(store.set_pinned(user, unread_thread, on).await.unwrap());
        assert!(store.set_archived(user, unread_thread, on).await.unwrap());
    }
    store
        .set_snoozed(user, unread_thread, 4_000_000_000)
        .await
        .unwrap();
    store.set_snoozed(user, unread_thread, 0).await.unwrap();
    assert!(store.mark_read(user, unread_thread).await.unwrap());
    assert_eq!(
        store
            .reader_view(user, unread_thread)
            .await
            .unwrap()
            .map(|v| v.unread),
        Some(false),
        "a reader's acts leave the conversation theirs and read"
    );
}

/// `user` must hold messages in `own_thread` and none in `stranger_thread`.
pub async fn check_message_reads<S: super::MessageReads>(
    store: &S,
    user: &str,
    own_thread: &str,
    stranger_thread: &str,
) {
    let mine = store.thread_messages(user, own_thread).await.unwrap();
    assert!(!mine.is_empty(), "the reader's conversation lists nothing");
    for m in &mine {
        assert_eq!(
            m.thread_id, own_thread,
            "a listed message is in another conversation"
        );
    }
    let first = &mine[0];
    let by_uid = store.message_by_uid(user, first.uid).await.unwrap();
    assert_eq!(
        by_uid.map(|m| m.message_id),
        Some(first.message_id.clone()),
        "the uid of a listed message finds it"
    );
    let by_mid = store
        .message_by_message_id(user, &first.message_id)
        .await
        .unwrap();
    assert_eq!(
        by_mid.map(|m| m.uid),
        Some(first.uid),
        "its Message-ID finds the same copy"
    );
    assert!(
        store
            .thread_messages(user, stranger_thread)
            .await
            .unwrap()
            .is_empty(),
        "a stranger's conversation lists something"
    );
    assert!(
        store
            .message_by_uid(user, u32::MAX)
            .await
            .unwrap()
            .is_none(),
        "a uid the reader never had finds something"
    );
}

/// `user` must be in `unheld_thread`, which is not held and was never
/// released, and in nothing called `stranger_thread`. Releasing held mail
/// is compared across stores with mail that arrived held, which takes the
/// intake to set up.
pub async fn check_hold_store<S: super::HoldStore>(
    store: &S,
    user: &str,
    unheld_thread: &str,
    stranger_thread: &str,
    own_message_id: &str,
) {
    assert!(
        store
            .fraud_verdict(user, own_message_id)
            .await
            .unwrap()
            .is_some(),
        "the reader's own message has no verdict answer"
    );
    assert_eq!(
        store
            .fraud_verdict(user, "<nobody-has-this@nowhere.test>")
            .await
            .unwrap(),
        None,
        "a message the reader never had answers a verdict"
    );
    let (_, held) = store.held_page(user, None, 1000).await.unwrap();
    let (none, same) = store.held_page(user, None, 0).await.unwrap();
    assert!(none.is_empty(), "a page of 0 has rows");
    assert_eq!(same, held, "asking only for the count changes the count");
    assert_eq!(
        store.held(user, stranger_thread).await.unwrap(),
        None,
        "a stranger's conversation reads as theirs"
    );
    assert_eq!(
        store.held(user, unheld_thread).await.unwrap(),
        Some(false),
        "ordinary mail reads as held"
    );
    assert!(
        store
            .releases(user, unheld_thread)
            .await
            .unwrap()
            .is_empty(),
        "mail never held has releases"
    );
}

/// `user` must be in `own_thread` and not in `stranger_thread`, and have no
/// label named "check-label" or "check-label-renamed".
pub async fn check_label_store<S: super::LabelStore>(
    store: &S,
    user: &str,
    own_thread: &str,
    stranger_thread: &str,
) {
    use super::LabelFailure;
    use mailrs_core_api::method::label::{LABEL_COLORS, LabelError};
    let color = LABEL_COLORS[0];
    let label = store
        .create_label(user, "check-label", color, 1)
        .await
        .unwrap();
    assert!(
        matches!(
            store.create_label(user, "check-label", color, 2).await,
            Err(LabelFailure::Refused(LabelError::Taken(_)))
        ),
        "a second label of the same name was made"
    );
    let renamed = store
        .update_label(user, &label.id, Some("check-label-renamed"), None)
        .await
        .unwrap();
    assert_eq!(renamed.name, "check-label-renamed");
    assert!(
        store
            .labels(user)
            .await
            .unwrap()
            .iter()
            .any(|l| l.id == label.id && l.name == "check-label-renamed"),
        "the renamed label is not listed"
    );
    assert!(
        matches!(
            store
                .set_label(user, &label.id, stranger_thread, true)
                .await,
            Err(LabelFailure::Refused(LabelError::NotFound))
        ),
        "a stranger's conversation took the label"
    );
    store
        .set_label(user, &label.id, own_thread, true)
        .await
        .unwrap();
    store
        .set_label(user, &label.id, own_thread, false)
        .await
        .unwrap();
    assert!(store.delete_label(user, &label.id).await.unwrap());
    assert!(
        !store.delete_label(user, &label.id).await.unwrap(),
        "a deleted label was deleted again"
    );
    let replacement = store
        .create_label(user, "check-label", color, 3)
        .await
        .unwrap();
    assert_ne!(
        label.id, replacement.id,
        "a cached id now identifies another label"
    );
    assert!(matches!(
        store
            .update_label(user, &label.id, Some("stale"), None)
            .await,
        Err(LabelFailure::Refused(LabelError::NotFound))
    ));
    assert!(store.delete_label(user, &replacement.id).await.unwrap());
}

/// `address` must have no account; one is made there.
pub async fn check_account_store<S: super::AccountStore>(store: &S, address: &str) {
    use super::{AccountPatch, NewAccount};
    let domain = address.rsplit_once('@').map(|(_, d)| d).unwrap_or("");
    assert!(
        store.account(address).await.unwrap().is_none(),
        "the address already has an account"
    );
    assert!(
        !store
            .patch_account(address, AccountPatch::DisplayName("x"))
            .await
            .unwrap(),
        "an account that does not exist was changed"
    );
    let new = NewAccount {
        active: true,
        identity: mailrs_core_api::method::admin::AccountIdentity::generate(),
        address,
        domain,
        display_name: "Check",
        password_hash: "hash-1",
        created_at: 1_700_000_000,
        quota_bytes: 1024,
    };
    assert!(
        !store.exists(address).await.unwrap(),
        "exists before it is made"
    );
    assert!(store.insert_account(&new).await.unwrap());
    let duplicate = NewAccount {
        display_name: "Second request",
        password_hash: "hash-2",
        ..new
    };
    assert!(!store.insert_account(&duplicate).await.unwrap());
    assert!(
        store.exists(address).await.unwrap(),
        "the new account does not exist"
    );
    let made = store
        .account(address)
        .await
        .unwrap()
        .expect("the new account is not found");
    let identity = made
        .public
        .identity
        .expect("new directory account has stable IDs");
    assert_ne!(identity.principal_id.0, identity.mailbox_id.0);
    assert_eq!(made.public.display_name, "Check");
    assert_eq!(made.public.domain, domain);
    assert!(made.public.active, "a new account is inactive");
    assert_eq!(made.password_hash.as_deref(), Some("hash-1"));
    assert!(
        store
            .accounts()
            .await
            .unwrap()
            .iter()
            .any(|a| a.address == address),
        "the new account is not listed"
    );
    for p in [
        AccountPatch::DisplayName("Renamed"),
        AccountPatch::Quota(2048),
        AccountPatch::RecoveryEmail("back@up.test"),
        AccountPatch::ClearPassword {
            by: "op",
            at: 1_700_000_100,
        },
    ] {
        assert!(store.patch_account(address, p).await.unwrap());
    }
    let a = store.account(address).await.unwrap().unwrap();
    assert_eq!(a.public.identity, Some(identity));
    assert_eq!(a.public.display_name, "Renamed");
    assert_eq!(a.public.quota_bytes, 2048);
    assert_eq!(a.public.recovery_email.as_deref(), Some("back@up.test"));
    assert_eq!(
        a.password_hash.as_deref(),
        Some(""),
        "a cleared password still signs in"
    );
    assert_eq!(a.public.password_cleared_at, Some(1_700_000_100));
    assert_eq!(a.public.password_cleared_by.as_deref(), Some("op"));
    // the administrator's account list shows the clearing on the row
    let listed_cleared_at = |rows: Vec<mailrs_core_api::method::admin::AccountWire>| {
        rows.into_iter()
            .find(|a| a.address == address)
            .and_then(|a| a.password_cleared_at)
    };
    assert_eq!(
        listed_cleared_at(store.accounts().await.unwrap()),
        Some(1_700_000_100)
    );
    assert!(
        store
            .patch_account(address, AccountPatch::PasswordHash("hash-2"))
            .await
            .unwrap()
    );
    let a = store.account(address).await.unwrap().unwrap();
    assert_eq!(a.public.identity, Some(identity));
    assert_eq!(a.password_hash.as_deref(), Some("hash-2"));
    assert_eq!(
        a.public.password_cleared_at, None,
        "a password set still reads as cleared"
    );
    assert_eq!(a.public.password_cleared_by, None);
    assert_eq!(listed_cleared_at(store.accounts().await.unwrap()), None);
}
