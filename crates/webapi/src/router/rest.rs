//! Auth, JMAP, DAV, admin, and the unauthenticated surface.
//!
//! Split out of the 789-line `build_router` on 2026-08-02. The table is
//! built at process start, so a path string that fails to parse panics
//! there rather than on the first request.

use std::sync::Arc;

use axum::extract::DefaultBodyLimit;

use crate::handlers::management_login as management;
use crate::*;

#[path = "auth.rs"]
mod auth;
#[path = "ops.rs"]
mod ops;
#[path = "protocols.rs"]
mod protocols;
#[path = "rejudge.rs"]
mod rejudge;
#[path = "unauth.rs"]
mod unauth;

pub(super) use auth::{admin_routes, auth_routes};
pub(super) use protocols::{dav_routes, jmap_routes};
pub(super) use unauth::unauth_routes;

pub(super) fn management_enrollment_routes() -> axum::Router<std::sync::Arc<crate::WebState>> {
    use crate::handlers::management_enrollment::{finish, start};
    use axum::routing::get;
    use axum::routing::post;
    axum::Router::new()
        .route("/api/management/login/start", post(management::start))
        .route("/api/management/login/finish", post(management::finish))
        .route("/api/management/session", get(management::me))
        .route("/api/management/logout", post(management::logout))
        .route("/api/management/enrollment/start", post(start))
        .route("/api/management/enrollment/finish", post(finish))
        .layer(DefaultBodyLimit::max(64 * 1024))
}

/// Routes authorized by an installation administrator session. Instance-wide
/// operations share the scope guard, including those mounted by nested routers.
pub(super) fn management_domain_routes() -> axum::Router<Arc<WebState>> {
    let instance = axum::Router::new()
        .merge(installation_routes())
        .merge(screening_routes())
        .merge(delivery_routes())
        .merge(account_routes())
        .merge(audit_routes())
        .merge(group_and_config_routes());
    gated(instance)
}

/// The installation itself: service credentials, OAuth clients,
/// administrators, ownership, the management MCP endpoint and audit access.
fn installation_routes() -> axum::Router<Arc<WebState>> {
    use axum::routing::{delete, get, post};
    axum::Router::new()
        .route("/api/management/services", get(management::services::list))
        .route(
            "/api/management/services/{id}",
            axum::routing::put(management::services::create).delete(management::services::retire),
        )
        .route(
            "/api/admin/oauth-clients",
            get(handlers::oidc::list_oauth_clients).post(handlers::oidc::create_oauth_client),
        )
        .route(
            "/api/admin/oauth-clients/{client_id}",
            delete(handlers::oidc::delete_oauth_client),
        )
        .route(
            "/api/management/administrators/{id}/domains",
            axum::routing::put(management::set_delegated_domains),
        )
        .route(
            "/api/management/administrators",
            get(management::list_administrators).post(management::add_delegated_administrator),
        )
        .route(
            "/api/management/ownership",
            get(management::ownership::status).post(management::ownership::begin),
        )
        .route(
            "/api/management/ownership/{id}",
            delete(management::ownership::cancel),
        )
        .route(
            "/api/management/ownership/{id}/accept",
            post(management::ownership::accept),
        )
        .route("/api/management/mcp", post(management::mcp::handle))
        .route(
            "/api/management/audit-access",
            post(management::audit_access::issue),
        )
        .route(
            "/api/management/audit-access/{id}",
            delete(management::audit_access::revoke),
        )
}

/// Fraud rules, screening, reputation, DMARC reports and scam reports.
fn screening_routes() -> axum::Router<Arc<WebState>> {
    use axum::routing::{get, post};
    axum::Router::new()
        .merge(rejudge::rejudge_routes())
        .route(
            "/api/admin/fraud/rules/{rule}/triggers",
            get(handlers::rejudge::rule_triggers),
        )
        .route(
            "/api/admin/suppressions",
            get(handlers::admin::list_suppressions).delete(handlers::admin::clear_suppressions),
        )
        .route(
            "/api/admin/screening/observations",
            get(handlers::screening_admin::list).post(handlers::screening_admin::add),
        )
        .route(
            "/api/admin/screening/hashes",
            post(handlers::screening_admin::add_hash),
        )
        .route(
            "/api/admin/rbl-status",
            get(handlers::admin::get_rbl_status),
        )
        .route(
            "/api/admin/reputation",
            get(handlers::admin::get_reputation),
        )
        .route(
            "/api/admin/spam-feedback-stats",
            get(handlers::admin::get_spam_feedback_stats),
        )
        .route(
            "/api/admin/dane/tlsa",
            get(crate::handlers::smtp_monitor::dane_tlsa),
        )
        .route(
            "/api/admin/dmarc/reports",
            get(handlers::dmarc::list_reports),
        )
        .route(
            "/api/admin/dmarc/sources",
            get(handlers::dmarc::list_sources),
        )
        .route(
            "/api/admin/reports/pending",
            get(handlers::scam_report::pending),
        )
        .route(
            "/api/admin/reports/{report_id}/confirm",
            post(handlers::scam_report::confirm),
        )
        .route(
            "/api/admin/reports/{report_id}/dismiss",
            post(handlers::scam_report::dismiss),
        )
}

/// Queues, outbound pauses, the ops daemon, mail flow and store repair.
fn delivery_routes() -> axum::Router<Arc<WebState>> {
    use axum::routing::{get, post};
    axum::Router::new()
        .merge(ops::ops_routes())
        .route("/api/queue", get(handlers::complete::get_queue_stats))
        .route("/api/admin/flow", get(crate::handlers::admin_flow::flow))
        .route(
            "/api/admin/push-stats",
            get(crate::handlers::admin_push_stats::push_stats),
        )
        .route(
            "/api/admin/queues",
            get(handlers::complete::list_admin_queue),
        )
        .route(
            "/api/queue/{id}/retry",
            post(handlers::complete::queue_retry),
        )
        .route(
            "/api/admin/outbound/paused",
            get(handlers::admin_outbound_pause::list_paused),
        )
        .route(
            "/api/admin/outbound/paused/{address}/resume",
            post(handlers::admin_outbound_pause::resume),
        )
        .route(
            "/api/admin/reconcile-maildir",
            post(handlers::admin::reconcile_maildir),
        )
        .route(
            "/api/admin/cache/flush-conversations",
            post(handlers::admin::flush_conversations_cache),
        )
        .route(
            "/api/admin/ownerless-threads",
            get(handlers::admin_ownerless::list),
        )
        .route(
            "/api/admin/ownerless-threads/{thread_id}",
            axum::routing::delete(handlers::admin_ownerless::delete),
        )
        .route(
            "/api/admin/mock",
            get(crate::handlers::mock::admin::overview),
        )
        .route(
            "/api/admin/mock/settings",
            axum::routing::put(crate::handlers::mock::admin::save_settings),
        )
}

/// Domains, accounts and what hangs off an account.
fn account_routes() -> axum::Router<Arc<WebState>> {
    use axum::routing::{delete, get, post};
    axum::Router::new()
        .route(
            "/api/admin/protocol-logins",
            get(handlers::app_passwords::usage),
        )
        .route(
            "/api/admin/accounts/{address}/protocol-password",
            axum::routing::put(handlers::app_passwords::set_policy),
        )
        .route("/api/admin/domains", post(handlers::admin::add_domain))
        .route(
            "/api/admin/domains/{name}",
            delete(handlers::admin::remove_domain),
        )
        .route(
            "/api/admin/webhook-subscriptions",
            post(handlers::admin::create_webhook),
        )
        .route(
            "/api/admin/webhook-subscriptions/{id}",
            delete(handlers::admin::delete_webhook),
        )
        .route(
            "/api/admin/accounts/{address}/webhook-subscriptions",
            get(handlers::admin::list_webhooks),
        )
        .route(
            "/api/admin/accounts/{address}/sieve",
            get(handlers::admin::get_account_sieve)
                .post(handlers::admin::set_account_sieve)
                .delete(handlers::admin::delete_account_sieve),
        )
        .route(
            "/api/admin/accounts/{address}/password",
            post(handlers::admin::set_account_password),
        )
        .route(
            "/api/admin/accounts/{address}/agent-keys",
            get(handlers::admin::list_account_agent_keys),
        )
        .route(
            "/api/admin/accounts/{address}",
            delete(handlers::admin::remove_account),
        )
        .route(
            "/api/admin/accounts/{address}/restore",
            post(handlers::admin::restore_account),
        )
        .route(
            "/api/admin/accounts/{address}/groups",
            get(handlers::admin::list_account_groups),
        )
        .route(
            "/api/admin/accounts/{address}/send-as",
            get(handlers::admin::get_account_send_as).put(handlers::admin::set_account_send_as),
        )
        .route(
            "/api/admin/accounts/{address}/forwards",
            get(handlers::admin::get_account_forwards).put(handlers::admin::set_account_forwards),
        )
        .route(
            "/api/admin/password-clear/preview",
            post(handlers::admin_password_clear::preview),
        )
        .route(
            "/api/admin/password-clear",
            post(handlers::admin_password_clear::clear),
        )
        .route(
            "/api/admin/accounts/{address}/overrides",
            get(handlers::admin::get_account_overrides).put(handlers::admin::set_account_overrides),
        )
}

/// Sign-in events, the audit log, audited mail reads and exports.
fn audit_routes() -> axum::Router<Arc<WebState>> {
    use axum::routing::get;
    axum::Router::new()
        .route(
            "/api/admin/auth-events",
            get(handlers::admin_auth_events::list_auth_events),
        )
        .route("/api/admin/audit-log", get(handlers::admin::list_audit_log))
        .route(
            "/api/admin/audit-log/export",
            get(handlers::admin::export_audit_log),
        )
        .route(
            "/api/admin/shared/{gid}/{conv}/deleted-notes/{id}",
            get(handlers::shared_inbox::notes::deleted_original),
        )
        .route(
            "/api/admin/audit/conversations/{thread_id}/messages",
            get(handlers::complete::audit_conversation_messages),
        )
        .route(
            "/api/admin/audit/messages/{uid}/raw",
            get(handlers::complete::audit_message_raw),
        )
        .route(
            "/api/admin/audit/accounts",
            get(handlers::complete::audit_accounts),
        )
        .route(
            "/api/admin/audit/conversations",
            get(handlers::complete::audit_conversations),
        )
        .route(
            "/api/admin/audit/conversations/{thread_id}",
            get(handlers::complete::audit_conversation_detail),
        )
        .route("/api/admin/export", get(handlers::admin::admin_export))
        .route(
            "/api/admin/masked-submissions",
            get(handlers::masked_email::list_submissions),
        )
}

/// Greylist lists, system configuration, permission groups and email groups.
fn group_and_config_routes() -> axum::Router<Arc<WebState>> {
    use axum::routing::{delete, get};
    axum::Router::new()
        .route(
            "/api/admin/greylist/local-lists",
            get(handlers::complete::list_greylist_local)
                .post(handlers::complete::create_greylist_entry),
        )
        .route(
            "/api/admin/greylist/local-lists/{id}",
            delete(handlers::complete::delete_greylist_entry),
        )
        .route(
            "/api/admin/system-config",
            get(handlers::complete::get_system_config),
        )
        .route(
            // PUT and DELETE are what the admin page sends and what the
            // monolith serves. This lane had POST only, so editing or
            // resetting a setting answered 405.
            "/api/admin/system-config/{key}",
            axum::routing::put(handlers::complete::put_system_config_key)
                .post(handlers::complete::put_system_config_key)
                .delete(handlers::complete::delete_system_config_key),
        )
        .route(
            "/api/admin/groups",
            get(handlers::complete::list_groups).post(handlers::complete::create_group),
        )
        .route(
            "/api/admin/groups/{id}",
            axum::routing::delete(handlers::complete::delete_group),
        )
        .route(
            "/api/admin/groups/{id}/permissions",
            get(handlers::complete::get_group_permissions)
                .put(handlers::complete::set_group_permissions)
                .post(handlers::complete::set_group_permissions),
        )
        .route(
            "/api/admin/groups/{id}/members",
            get(handlers::complete::list_group_members).post(handlers::complete::add_group_member),
        )
        .route(
            "/api/admin/groups/{id}/members/{address}",
            delete(handlers::complete::remove_group_member),
        )
        .route(
            "/api/admin/permissions",
            get(handlers::complete::list_permissions),
        )
        .route(
            "/api/admin/email-groups",
            get(handlers::complete::list_email_groups).post(handlers::complete::create_email_group),
        )
        .route(
            "/api/admin/email-groups/{id}",
            axum::routing::delete(handlers::complete::delete_email_group),
        )
        .route(
            "/api/admin/email-groups/{id}/members",
            get(handlers::admin::list_email_group_members)
                .post(handlers::admin::add_email_group_member),
        )
        .route(
            "/api/admin/email-groups/{id}/members/{address}",
            axum::routing::delete(handlers::admin::remove_email_group_member),
        )
        .route(
            "/api/admin/email-groups/{id}/shared",
            axum::routing::put(handlers::shared_inbox::set_group_shared),
        )
}

/// The instance routes behind their scope guard, beside the routes a
/// domain administrator may also reach, all behind the session gate.
fn gated(instance: axum::Router<Arc<WebState>>) -> axum::Router<Arc<WebState>> {
    use axum::middleware::from_fn;
    use axum::routing::{delete, get, post};
    let instance = instance.route_layer(from_fn(management::instance_only));
    axum::Router::new()
        .route(
            "/api/management/authenticator/start",
            post(management::authenticator::start),
        )
        .route(
            "/api/management/authenticator/finish",
            post(management::authenticator::finish),
        )
        .route(
            "/api/management/authenticator/remove",
            post(management::authenticator::remove),
        )
        .route("/api/management/passkeys", get(management::devices::list))
        .route(
            "/api/management/passkeys/start",
            post(management::devices::start),
        )
        .route(
            "/api/management/passkeys/finish",
            post(management::devices::finish),
        )
        .route(
            "/api/management/passkeys/{id}",
            delete(management::devices::remove),
        )
        .route(
            "/api/management/sessions/revoke",
            post(management::revoke_sessions),
        )
        .route("/api/admin/domains", get(handlers::admin::list_domains))
        .route(
            "/api/admin/domains/{name}/check",
            post(handlers::admin::check_domain_dns),
        )
        .route(
            "/api/admin/aliases",
            get(handlers::admin::list_aliases).post(handlers::admin::add_alias),
        )
        .route(
            "/api/admin/aliases/{id}",
            delete(handlers::admin::remove_alias),
        )
        .route(
            "/api/admin/accounts/{address}/quota",
            get(handlers::admin::get_account_quota).post(handlers::admin::set_account_quota),
        )
        .route(
            "/api/admin/accounts",
            get(handlers::admin::list_accounts).post(handlers::admin::add_account),
        )
        .route(
            "/api/admin/accounts/{address}",
            axum::routing::put(handlers::admin::update_account),
        )
        .merge(instance)
        .route_layer(from_fn(management::management_gate))
}
