//! Each protocol verifies the owner recorded when a device password was issued.
use mailrs_core_api::method::admin::AccountIdentity;
use mailrs_mail_protocols::backend::{Directory, Protocol};
use mailrs_receiver::{CoreCredentialStore, CredentialStore};

use super::{ALICE, BOB, accounts, harness};

async fn check_directory<D: Directory>(
    directory: &D,
    owner: AccountIdentity,
    other: AccountIdentity,
) {
    for protocol in [Protocol::Imap, Protocol::Pop3, Protocol::ManageSieve] {
        assert!(
            directory
                .open_for_device(ALICE, protocol, Some(owner.credential_owner()))
                .await
                .unwrap()
                .is_some()
        );
        for mismatched in [None, Some(other.credential_owner())] {
            assert!(
                directory
                    .open_for_device(ALICE, protocol, mismatched)
                    .await
                    .unwrap()
                    .is_none()
            );
        }
    }
}

#[tokio::test]
async fn device_ownership_is_checked_at_the_submission_and_mailbox_directories() {
    let c = harness::start_on("mem://device-owner-fastcore", "mem://device-owner-sql").await;
    let mut differences = harness::Diffs::default();
    accounts::seed(&c, &mut differences).await;
    assert!(differences.0.is_empty());
    let pg = &c.pg_core_state;
    let sql_dir = crate::protocols::PgDirectory {
        mailbox: pg.mailbox.clone(),
        domain: Some(pg.domain.clone()),
        users: std::sync::Arc::new(crate::users::UserStore::empty()),
        ldap: None,
        message_store: crate::message_store::default_store(),
        events: pg.event_bus.clone(),
        maildir_root: pg.maildir_root.clone(),
        hostname: "example.test".into(),
        net_url: pg.net_url.clone(),
    };
    let fast_dir = mailrs_fastcore::FastcoreDirectory::new(
        c.fastcore_state.clone(),
        c.fastcore_state.maildir_root.clone().into(),
    );
    for (client, url, fast) in [
        (&c.fastcore, &c.fastcore_http, true),
        (&c.pg_core, &c.pg_core_http, false),
    ] {
        let owner = client
            .login_principal(ALICE)
            .await
            .unwrap()
            .identity
            .unwrap();
        let other = client.login_principal(BOB).await.unwrap().identity.unwrap();
        let submission = CoreCredentialStore::new(url.clone(), String::new());
        assert!(
            submission
                .permits_device(ALICE, Some(owner.credential_owner()))
                .await
                .unwrap()
        );
        for wrong in [None, Some(other.credential_owner())] {
            assert!(!submission.permits_device(ALICE, wrong).await.unwrap());
        }
        if fast {
            check_directory(&fast_dir, owner, other).await;
        } else {
            check_directory(&sql_dir, owner, other).await;
        }
    }
}
