//! First-factor registration against the real HTTP router and network store.
#[path = "management_enrollment/delegated_accounts.rs"]
mod delegated_accounts;
#[path = "management_enrollment/delegated_denials.rs"]
mod delegated_denials;
#[path = "management_enrollment/delegated_settings.rs"]
mod delegated_settings;
#[path = "management_enrollment/delegation.rs"]
mod delegation;
#[path = "management_enrollment/delivery_reports.rs"]
mod delivery_reports;
#[path = "management_enrollment/forwards.rs"]
mod forwards;
#[path = "management_enrollment/founder.rs"]
mod founder;
#[path = "management_enrollment/http.rs"]
mod http;
mod live;
#[path = "management_enrollment/maintenance.rs"]
mod maintenance;
#[path = "live/management.rs"]
mod management;
#[path = "management_enrollment/mock.rs"]
mod mock;
#[path = "management_enrollment/oauth_clients.rs"]
mod oauth_clients;
#[path = "management_enrollment/operators.rs"]
mod operators;
#[path = "management_enrollment/passkeys.rs"]
mod passkeys;
#[path = "management_enrollment/recall.rs"]
mod recall;
#[path = "management_enrollment/recovery.rs"]
mod recovery;
#[path = "management_enrollment/screening.rs"]
mod screening;
#[path = "management_enrollment/send_as.rs"]
mod send_as;
#[path = "management_enrollment/services.rs"]
mod services;
#[path = "management_enrollment/session.rs"]
mod session;
#[path = "management_enrollment/session_lifetime.rs"]
mod session_lifetime;
#[path = "management_enrollment/sieve.rs"]
mod sieve;
#[path = "management_enrollment/suppressions.rs"]
mod suppressions;
#[path = "management_enrollment/webhooks.rs"]
mod webhooks;

use base64::{Engine, engine::general_purpose::URL_SAFE_NO_PAD};
use mailrs_core_sidestate::installation::{enrollment::issue, initialize};

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn register_and_persist_a_founders_passkey_without_a_mailbox() {
    const ORIGIN: &str = "https://admin.example.test";
    let (_server, url) = mailrs_test_docker::kevy::kevy_server().await;
    let maildir = tempfile::tempdir().unwrap();
    std::fs::create_dir_all(maildir.path().join("maintenance.test/operator/new")).unwrap();
    std::fs::write(
        maildir.path().join("maintenance.test/operator/new/sample"),
        b"sample",
    )
    .unwrap();
    // This integration binary contains only this test.
    unsafe {
        std::env::set_var("MAILRS_ADMIN_ORIGIN", ORIGIN);
        std::env::set_var("MAILRS_MAILDIR", maildir.path());
        std::env::set_var("MAILRS_KEVY_URL", &url);
    }
    let live = live::start(&url).await;
    let mut db = kevy_client::Connection::connect(&url).unwrap();
    let admin = initialize(&mut db, "Test.Owner").unwrap();
    let grant = URL_SAFE_NO_PAD.encode([7; 32]);
    issue(&mut db, "test.owner", &grant).unwrap();
    let mut authenticator =
        founder::enroll(&live, ORIGIN, &mut db, &admin.founding_admin_id, &grant).await;
    let signed = session::check(&live, &mut authenticator, ORIGIN, &mut db).await;
    session_lifetime::check(&live, &mut authenticator, ORIGIN, &mut db, signed).await;
    let owner_cookie = recovery::check(
        &live,
        ORIGIN,
        &mut db,
        &admin.founding_admin_id,
        &grant,
        authenticator,
    )
    .await;
    passkeys::check(&live, ORIGIN, &owner_cookie).await;
    operators::check(
        &live,
        ORIGIN,
        &mut db,
        &admin.founding_admin_id,
        &owner_cookie,
    )
    .await;
    delegation::check(&live, ORIGIN, &owner_cookie).await;
}
