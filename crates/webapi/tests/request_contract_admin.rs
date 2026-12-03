//! The bodies the admin console sends, against the structs the
//! handlers read.
//!
//! Split from `request_contract.rs` by who sends the request: this file
//! is the admin console, that one is the mail client. Both read the
//! same fixture directory and `every_fixture_has_a_test` in
//! `request_contract_registry.rs` covers every file in it, so a fixture
//! cannot land here unread.

mod common;
use common::parse;
use mailrs_webapi::handlers;

#[test]
fn greylist_add_body_matches() {
    let v: handlers::complete::CreateGreylistRequest = parse("greylist-local-add");
    assert_eq!(v.kind, "domain");
    assert_eq!(v.list, "blacklist");
    assert_eq!(v.value, "spam.example.com");
    assert_eq!(v.note, None);
}

#[test]
fn email_group_create_body_matches() {
    let v: handlers::groups::CreateEmailGroupRequest = parse("email-group-create");
    assert_eq!(v.address, "team@golia.jp");
    // The two that were silently dropped until 2026-07-30.
    assert_eq!(v.domain, "golia.jp");
    assert_eq!(v.description, "engineering");
}

#[test]
fn alias_create_body_matches() {
    // the alias store holds the pair only; the domain is the source's
    let v: handlers::admin_directory::AddAliasRequest = parse("alias-create");
    assert_eq!(v.source_address, "devops@golia.jp");
    assert_eq!(v.target_address, "lihao@golia.jp");
}

#[test]
fn account_create_body_matches() {
    let v: mailrs_core_api::method::admin::AddAccountRequest = parse("account-create");
    assert_eq!(v.address.as_str(), "qa@golia.jp");
    assert_eq!(v.display_name, "QA");
    assert_eq!(v.password, "not-a-real-password");
}

#[test]
fn account_password_body_matches() {
    let v: handlers::admin_directory::SetAccountPasswordRequest = parse("account-password-set");
    assert_eq!(v.password, "not-a-real-password");
}

/// After a compromise the reset names every key it was shown; a dropped
/// field would make it a routine reset that leaves the keys working.
#[test]
fn account_password_compromised_body_matches() {
    let v: handlers::admin_directory::SetAccountPasswordRequest =
        parse("account-password-set-compromised");
    assert_eq!(v.password, "not-a-real-password");
    assert_eq!(v.compromised.expect("compromised").revoke_key_ids, [3, 7]);
}

/// Releasing a paused account names what becomes of its held mail; a
/// misspelt value would be refused rather than read as one or the other.
#[test]
fn outbound_resume_body_matches() {
    let v: handlers::admin_outbound_pause::ResumeRequest = parse("outbound-resume");
    assert_eq!(v.held, handlers::admin_outbound_pause::HeldChoice::Send);
}

#[test]
fn account_send_as_body_matches() {
    let v: mailrs_core_api::method::admin::SendAsList = parse("account-send-as-set");
    assert_eq!(v.send_as, vec!["noreply@golia.jp"]);
    // a misspelt field is refused, not read as "no grants"
    assert!(
        serde_json::from_str::<mailrs_core_api::method::admin::SendAsList>(
            r#"{"sendAs":["noreply@golia.jp"]}"#
        )
        .is_err()
    );
}

#[test]
fn account_forwards_body_matches() {
    let v: handlers::admin_directory::LocalForwards = parse("account-forwards-set");
    assert_eq!(v.forward_to, vec!["lihao@golia.jp"]);
    assert!(
        serde_json::from_str::<handlers::admin_directory::LocalForwards>(
            r#"{"forwardTo":["lihao@golia.jp"]}"#
        )
        .is_err()
    );
}

#[test]
fn domain_create_body_matches() {
    let v: mailrs_core_api::method::admin::AddDomainRequest = parse("domain-create");
    assert_eq!(v.name, "golia.jp");
}

#[test]
fn group_permissions_body_matches() {
    let v: handlers::groups::SetGroupPermissionsRequest = parse("group-permissions-set");
    assert_eq!(v.permissions, vec!["admin.accounts", "admin.aliases"]);
}

#[test]
fn credential_bodies_match() {
    let login: handlers::auth::LoginRequest = parse("login");
    assert_eq!(login.address, "lihao@golia.jp");
    assert_eq!(login.password, "not-a-real-password");
    // Absent unless the account has TOTP; present-and-absent must both parse.
    assert_eq!(login.totp_code, None);

    let change: handlers::auth::ChangePasswordRequest = parse("change-password");
    assert_eq!(change.current_password, "not-a-real-old-password");
    assert_eq!(change.new_password, "not-a-real-new-password");

    let reset: handlers::auth_recovery::ResetPasswordRequest = parse("reset-password");
    assert_eq!(reset.token, "0197f3c2-4a1b-7d31-9e55-2c8a1f0b6d44");
    assert_eq!(reset.new_password, "not-a-real-password");
}

#[test]
fn agent_key_create_body_matches() {
    let v: handlers::apps_keys::CreateAgentKeyRequest = parse("agent-key-create");
    assert_eq!(v.name, "ci-bot");
    assert_eq!(v.expires_at.unwrap().timestamp(), 1893456000);
    assert_eq!(v.scopes, vec!["mail:read", "mail:send"]);
}

#[test]
fn remaining_admin_bodies_match() {
    let account: handlers::admin_directory::UpdateAccountRequest = parse("account-update");
    assert_eq!(account.display_name.as_deref(), Some("QA Team"));

    let group: handlers::groups::CreateGroupRequest = parse("group-create");
    assert_eq!(group.name, "admins");
    assert_eq!(group.description, "Full administrative access");

    let member: handlers::groups::AddGroupMemberRequest = parse("group-members-add");
    assert_eq!(member.address, "qa@golia.jp");

    // The email-group membership body has the same one field and its own
    // handler, so it gets its own fixture rather than sharing one — two
    // paths that happen to agree today are not one contract.
    let eg_member: handlers::groups::AddGroupMemberRequest = parse("email-group-members-add");
    assert_eq!(eg_member.address, "qa@golia.jp");
}

/// TOTP enable and disable send the same one-field body to two handlers.
///
#[test]
fn account_sieve_body_matches() {
    let v: handlers::admin_ops::SetSieveRequest = parse("account-sieve-set");
    assert!(v.script.starts_with("require [\"fileinto\"];\n"));
    assert!(v.script.contains("fileinto \"Notifications\";"));
    assert!(v.script.ends_with('\n'), "the trailing newline survives");
}

#[test]
fn system_config_body_matches() {
    let v: handlers::system_config::SetSystemConfigRequest = parse("system-config-set");
    assert_eq!(v.value, "mailrs");
}

/// Removing a sign-in method.
///
#[test]
fn identity_unlink_body_matches() {
    let v: handlers::external_login::UnlinkRequest = parse("identity-unlink");
    assert_eq!(v.issuer, "https://accounts.google.com");
    assert_eq!(v.subject, "1029384756");
}

/// The ops daemon's silence and maintenance bodies, as the admin page
/// sends them; the handler refuses any field it does not know, so the page
/// cannot name who made the change.
#[test]
fn ops_bodies_match() {
    use handlers::admin_ops_daemon::{MaintenanceAction, MaintenanceRequest, SilenceRequest};
    let s: SilenceRequest = parse("ops-silence-set");
    assert_eq!(
        (
            s.rule.as_str(),
            s.object.as_deref(),
            s.for_secs,
            s.reason.as_str()
        ),
        ("spool_quarantined", Some("spool"), 3600, "known file")
    );
    let e: handlers::admin_ops_daemon::EndSilenceRequest = parse("ops-silence-end");
    assert_eq!(e.reason, "fixed");
    let m: MaintenanceRequest = parse("ops-maintenance-start");
    assert_eq!(
        (m.action, m.for_secs, m.reason.as_str()),
        (MaintenanceAction::Start, Some(7200), "upgrade")
    );
}
