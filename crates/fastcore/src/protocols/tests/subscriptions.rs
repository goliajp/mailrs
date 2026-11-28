//! An account's subscription choices survive closing and reopening embedded Kevy.
use super::super::account::FastcoreAccount;
use super::super::real::RealAccount;
use super::{FastcoreState, USER};
use mailrs_mail_protocols::backend::Account;
use std::sync::Arc;

#[tokio::test]
async fn subscriptions_survive_store_restart_and_belong_to_one_account() {
    let root = tempfile::tempdir().unwrap();
    let config = kevy_embedded::Config::default().with_persist(root.path());
    let reopen = || {
        Arc::new(FastcoreState::new(
            mailrs_mailbox_kevy::KevyMailboxStore::new(Arc::new(
                kevy_embedded::Store::open(config.clone()).unwrap(),
            )),
        ))
    };
    let account = |state, user: &str| {
        FastcoreAccount::Real(RealAccount {
            state,
            user: user.to_owned(),
            maildir_root: root.path().join("maildir"),
        })
    };
    {
        let alice = account(reopen(), USER);
        alice.set_subscribed("Trash", false).await.unwrap();
    }
    let state = reopen();
    let alice = account(state.clone(), USER);
    let bob = account(state, "bob@golia.example.test");
    assert_eq!(alice.unsubscribed().await.unwrap(), ["Trash"]);
    assert!(bob.unsubscribed().await.unwrap().is_empty());
    bob.set_subscribed("Trash", false).await.unwrap();
    alice.set_subscribed("Trash", true).await.unwrap();
    assert!(alice.unsubscribed().await.unwrap().is_empty());
    assert_eq!(bob.unsubscribed().await.unwrap(), ["Trash"]);
}

#[tokio::test]
async fn a_subscribed_parent_keeps_its_children_flag_after_the_child_is_hidden() {
    use super::{Imap, PASSWORD, directory, tagged};

    let tmp = tempfile::tempdir().unwrap();
    let dir = directory(super::state(), tmp.path());
    let login = format!("LOGIN {USER} \"{PASSWORD}\"");
    let mut client = Imap::connect(&dir).await;
    for cmd in [
        &login[..],
        "CREATE Work",
        "CREATE Work/West",
        "UNSUBSCRIBE Work/West",
    ] {
        let reply = client.cmd(cmd).await;
        assert!(tagged(&reply).contains(" OK "), "{reply}");
    }
    let mut second = Imap::connect(&dir).await;
    second.cmd(&login).await;
    let rows = second.cmd("LSUB \"\" *").await;
    assert!(rows.contains("(\\HasChildren) \"/\" Work\r\n"), "{rows}");
    assert!(!rows.contains("Work/West"), "{rows}");
    let selected = second.cmd("SELECT Work/West").await;
    assert!(tagged(&selected).contains(" OK "), "{selected}");
    for cmd in ["RENAME Work Filed", "CREATE Work", "CREATE Work/West"] {
        let reply = client.cmd(cmd).await;
        assert!(tagged(&reply).contains(" OK "), "{reply}");
    }
    let rows = second.cmd("LSUB \"\" *").await;
    assert!(
        rows.contains("Filed/West") && !rows.contains("Work/West"),
        "{rows}"
    );
    assert!(rows.contains("(\\HasChildren) \"/\" Work\r\n"), "{rows}");
}
