// CARVE-OUT: pure route registration; the builder chain is the table
//! The core-RPC route table.
//!
//! Split out of `core_rpc/mod.rs` on 2026-08-02. `route_parity_lock` in `tests/parity.rs` is
//! what holds this table to the fastcore lane's — the two cores serve one client, so a path
//! here and not there is a feature that works or 404s depending on which is deployed.

use mailrs_core_api::method::label as lb;

use mailrs_core_api::method::rethread;
use mailrs_core_routes::message as msgs;
use mailrs_core_routes::thread as shared;
use std::sync::Arc;

use axum::Router;
use axum::routing::{delete, get, post, put};

use super::*;

/// Build the full router with all per-method routes mounted (checklist 2.2)
/// + bearer auth middleware on the authenticated subtree (checklist 2.5).
///
/// Healthz/readyz remain unauthenticated (LB/orchestrator probes).
/// Empty `secret` disables auth entirely — dev-only mode.
pub(super) fn build_full_router(state: Arc<CoreRpcState>, secret: String) -> Router {
    use mailrs_core_api::method::admin as adm_paths;
    use mailrs_core_api::method::conversation as conv_paths;
    use mailrs_core_api::method::import as import_paths;
    use mailrs_core_api::method::mailbox as mb_paths;
    use mailrs_core_api::method::message as msg_paths;
    use mailrs_core_api::method::message_index as mix;
    use mailrs_core_api::method::senders as senders_paths;
    use mailrs_core_api::method::sent as sent_paths;
    use mailrs_core_api::method::shared as shared_paths;
    use mailrs_core_api::method::thread as th_paths;

    let base = mailrs_core_api::server::base_router(state.clone());

    // ── conversations (Rock 1 + categories + counts) ─────────────────
    let convo = Router::new()
        .route(
            rethread::PATH_SPLIT_MESSAGE,
            post(handlers::rethread::split_message),
        )
        .route(
            "/v1/admin/maintenance:bayes-bootstrap",
            post(handlers::bayes::bootstrap),
        )
        .route(
            "/v1/admin/maintenance:bayes-rebuild-v2",
            post(mailrs_core_routes::bayes_rebuild::rebuild::<CoreRpcState>),
        )
        .route(
            "/v1/admin/maintenance:backfill-attachment-text",
            post(handlers::attachment_backfill::handle),
        )
        .route(
            "/v1/admin/maintenance:screening-replay",
            post(mailrs_core_routes::screening_replay::route::<CoreRpcState>),
        )
        .route(
            "/v1/admin/maintenance:fraud-rescan",
            post(mailrs_core_routes::fraud_rescan::route::<CoreRpcState>),
        )
        // read-only: what the re-judge has done and would have done
        .route(
            "/v1/admin/maintenance:rejudge-status",
            get(mailrs_core_routes::rejudge::status),
        )
        .route(
            "/v1/admin/maintenance:rejudge-now",
            post(mailrs_core_routes::rejudge::now::<CoreRpcState>),
        )
        .route(
            "/v1/admin/maintenance:spoof-landing",
            post(handlers::spoof_landing::report),
        )
        // read-only: the audit chain, kept in the network kevy, checked now
        .route(
            "/v1/admin/maintenance:audit-verify",
            post(mailrs_core_sidestate::families::audit_chain::verify_route::<CoreRpcState>),
        )
        // read-only: which stored Sieve scripts the forwarding rules change
        .route(
            "/v1/admin/maintenance:sieve-survey",
            get(mailrs_core_routes::maintenance::sieve_survey::<CoreRpcState>),
        )
        .route(
            conv_paths::PATH_LIST_CONVERSATIONS,
            post(handlers::conversation::list_conversations),
        )
        .route(
            conv_paths::PATH_CONVERSATIONS_BY_THREAD_IDS,
            post(handlers::conversation::conversations_by_thread_ids),
        )
        .route(
            conv_paths::PATH_CONVERSATION_CATEGORIES,
            get(handlers::conversation::conversation_categories),
        )
        .route(
            conv_paths::PATH_UNSEEN_COUNT,
            get(handlers::conversation::unseen_count),
        )
        .with_state(state.clone());

    // ── mailboxes ───────────────────────────────────────────────────
    let mb = Router::new()
        .route(
            mb_paths::PATH_LIST_MAILBOXES,
            get(handlers::mailbox::list_mailboxes),
        )
        .route(
            mb_paths::PATH_FOLDER_STATUS,
            get(handlers::mailbox::folder_status),
        )
        .with_state(state.clone());

    // ── thread mutate ────────────────────────────────────────────────
    let th = Router::new()
        // GET lists, POST ingests — same URL as PATH_DELIVER_MESSAGE, so
        // the two share one method-chained route (separate .route() calls
        // on an identical path panic at startup).
        .route(
            th_paths::PATH_LIST_THREAD_MESSAGES,
            get(msgs::thread_messages::<CoreRpcState>).post(handlers::deliver::deliver_message),
        )
        .route(
            senders_paths::PATH_RECLASSIFY_SENDER,
            post(handlers::sender_rules::reclassify),
        )
        .route(
            senders_paths::PATH_RESTORE_SENDER,
            post(handlers::sender_rules::restore),
        )
        .route(
            senders_paths::PATH_RETAIN_SENDER,
            post(handlers::sender_rules::retain),
        )
        .route(
            senders_paths::PATH_ACCEPT_SENDERS,
            post(handlers::senders::accept_senders),
        )
        .route(shared_paths::PATH_ASSIGN, post(handlers::shared::assign))
        .route(shared_paths::PATH_STATE, post(handlers::shared::state))
        .route(
            shared_paths::PATH_CLAIM_REPLY,
            post(handlers::shared::claim),
        )
        .route(
            shared_paths::PATH_RELEASE_REPLY,
            post(handlers::shared::release),
        )
        .route(
            import_paths::PATH_IMPORT_MESSAGE,
            post(mailrs_core_routes::intake::import_message::<CoreRpcState>).layer(
                axum::extract::DefaultBodyLimit::max(import_paths::MAX_REQUEST_BYTES),
            ),
        )
        .route(
            sent_paths::PATH_FILE_SENT,
            post(mailrs_core_routes::intake::file_sent::<CoreRpcState>).layer(
                axum::extract::DefaultBodyLimit::max(sent_paths::MAX_REQUEST_BYTES),
            ),
        )
        .route(
            th_paths::PATH_MARK_READ,
            post(shared::mark_read::<CoreRpcState>),
        )
        .route(
            th_paths::PATH_MARK_UNREAD,
            post(shared::mark_unread::<CoreRpcState>),
        )
        .route(th_paths::PATH_STAR, post(shared::star::<CoreRpcState>))
        .route(th_paths::PATH_UNSTAR, post(shared::unstar::<CoreRpcState>))
        .route(th_paths::PATH_PIN, post(shared::pin::<CoreRpcState>))
        .route(th_paths::PATH_UNPIN, post(shared::unpin::<CoreRpcState>))
        .route(
            th_paths::PATH_ARCHIVE,
            post(shared::archive::<CoreRpcState>),
        )
        .route(
            th_paths::PATH_UNARCHIVE,
            post(shared::unarchive::<CoreRpcState>),
        )
        .route(
            lb::PATH_LABELS,
            get(mailrs_core_routes::label::list_labels::<CoreRpcState>)
                .post(mailrs_core_routes::label::create_label::<CoreRpcState>),
        )
        .route(
            lb::PATH_LABEL,
            post(mailrs_core_routes::label::update_label::<CoreRpcState>)
                .delete(mailrs_core_routes::label::delete_label::<CoreRpcState>),
        )
        .route(
            lb::PATH_THREAD_LABEL,
            post(mailrs_core_routes::label::label_thread::<CoreRpcState>)
                .delete(mailrs_core_routes::label::unlabel_thread::<CoreRpcState>),
        )
        .route(
            th_paths::PATH_PREFETCH_IMAGES,
            post(handlers::images::prefetch_images),
        )
        .route(th_paths::PATH_TRASH, post(handlers::trash::trash))
        .route(th_paths::PATH_UNTRASH, post(handlers::trash::untrash))
        .route(th_paths::PATH_EMPTY_TRASH, post(handlers::trash::empty))
        .route(th_paths::PATH_SNOOZE, put(shared::snooze::<CoreRpcState>))
        .route(
            th_paths::PATH_UNSNOOZE,
            delete(shared::unsnooze::<CoreRpcState>),
        )
        .route(
            th_paths::PATH_DELETE_THREAD,
            delete(handlers::thread::delete_thread),
        )
        .with_state(state.clone())
        .route_layer(axum::middleware::from_fn_with_state(
            super::thread_events::sink(state.clone()),
            mailrs_core_api::server::thread_events,
        ));

    // ── message read ─────────────────────────────────────────────────
    let msg = Router::new()
        .route(
            msg_paths::PATH_GET_MESSAGE_BY_UID_USER,
            get(msgs::message_by_uid::<CoreRpcState>),
        )
        .route(
            msg_paths::PATH_FIND_BY_MESSAGE_ID,
            get(msgs::message_by_message_id::<CoreRpcState>),
        )
        .route(
            mix::PATH_MESSAGE_INDEX,
            get(handlers::message::message_index),
        )
        .with_state(state.clone());

    // ── admin (auth hot path) ─────────────────────────────────────────
    let adm = Router::new()
        .route(
            adm_paths::PATH_EFFECTIVE_PERMISSIONS,
            get(handlers::admin::effective_permissions),
        )
        .route(
            adm_paths::PATH_SEND_AS,
            get(handlers::admin::get_send_as).put(handlers::admin::set_send_as),
        )
        .route(
            adm_paths::PATH_GET_ACCOUNT_HASH,
            get(mailrs_core_routes::account::account_with_hash::<CoreRpcState>),
        )
        .route(
            adm_paths::PATH_LIST_ACCOUNTS,
            get(mailrs_core_routes::account::list_accounts::<CoreRpcState>)
                .post(mailrs_core_routes::account::add_account::<CoreRpcState>),
        )
        .route(
            adm_paths::PATH_IMPORT_ACCOUNT,
            post(mailrs_core_routes::account::import_account::<CoreRpcState>),
        )
        .route(
            adm_paths::PATH_ENSURE_ACCOUNT_IDENTITY,
            post(mailrs_core_routes::account::ensure_identity::<CoreRpcState>),
        )
        .route(
            adm_paths::PATH_UPDATE_ACCOUNT,
            put(mailrs_core_routes::account::update_account::<CoreRpcState>)
                .delete(mailrs_core_routes::account::remove_account::<CoreRpcState>),
        )
        .route(
            adm_paths::PATH_RESTORE_ACCOUNT,
            post(mailrs_core_routes::account::restore_account::<CoreRpcState>),
        )
        .route(
            adm_paths::PATH_ACCOUNT_PROFILE,
            put(mailrs_core_routes::account::set_profile::<CoreRpcState>),
        )
        .route(
            adm_paths::PATH_SET_QUOTA,
            get(mailrs_core_routes::account::get_quota::<CoreRpcState>)
                .post(mailrs_core_routes::account::set_quota::<CoreRpcState>),
        )
        .route(
            adm_paths::PATH_QUOTA_LIMITS,
            post(mailrs_core_routes::maintenance::quota_limits::<CoreRpcState>),
        )
        .route(
            adm_paths::PATH_ACCOUNT_PURGE,
            post(mailrs_core_routes::purge::account_purge::<CoreRpcState>),
        )
        .route(
            adm_paths::PATH_GROUP_PURGE,
            post(mailrs_core_routes::purge::group_purge::<CoreRpcState>),
        )
        .route(
            adm_paths::PATH_BACKFILL_SENT_TO,
            post(mailrs_core_routes::maintenance::backfill_sent_to::<CoreRpcState>),
        )
        .route(
            adm_paths::PATH_USAGE_DRIFT,
            get(mailrs_core_routes::maintenance::usage_drift::<CoreRpcState>)
                .post(mailrs_core_routes::maintenance::usage_drift_apply::<CoreRpcState>),
        )
        .route(
            adm_paths::PATH_UPDATE_RECOVERY_EMAIL,
            post(mailrs_core_routes::account::set_recovery_email::<CoreRpcState>),
        )
        .route(
            adm_paths::PATH_SET_ACCOUNT_PASSWORD,
            post(mailrs_core_routes::account::set_password::<CoreRpcState>),
        )
        .route(
            adm_paths::PATH_CLEAR_ACCOUNT_PASSWORD,
            post(mailrs_core_routes::account::clear_password::<CoreRpcState>),
        )
        // the operator's clearing, on the host only: see password_clear
        .route(
            adm_paths::PATH_OPERATOR_PASSWORD_CLEAR,
            post(mailrs_core_sidestate::families::password_clear::operator_clear::<CoreRpcState>),
        )
        .route(
            adm_paths::PATH_OPERATOR_PASSWORD_CLEAR_PREVIEW,
            post(mailrs_core_sidestate::families::password_clear::operator_preview::<CoreRpcState>),
        )
        .route(
            adm_paths::PATH_OWNERLESS_THREADS,
            get(handlers::admin::ownerless_threads),
        )
        .route(
            adm_paths::PATH_DELETE_OWNERLESS_THREAD,
            post(handlers::admin::delete_ownerless_thread),
        )
        .route(
            mailrs_core_api::method::report::PATH_REPORT_MESSAGE,
            post(mailrs_core_routes::intake::report::<CoreRpcState>),
        )
        .route(
            mailrs_core_api::method::report::PATH_REPORT_OUTCOME,
            get(mailrs_core_routes::intake::outcome::<CoreRpcState>),
        )
        .route(
            mailrs_core_api::method::report::PATH_PENDING_REPORTS,
            get(mailrs_core_routes::intake::pending::<CoreRpcState>),
        )
        .route(
            mailrs_core_api::method::report::PATH_CONFIRM_REPORT,
            post(mailrs_core_routes::intake::confirm::<CoreRpcState>),
        )
        .route(
            mailrs_core_api::method::report::PATH_DISMISS_REPORT,
            post(mailrs_core_routes::intake::dismiss::<CoreRpcState>),
        )
        .route(
            adm_paths::PATH_SET_MESSAGE_FLAGS,
            post(handlers::admin::set_message_flags),
        )
        .route(
            "/v1/admin/aliases:local",
            get(handlers::admin::list_local_aliases).post(handlers::admin::upsert_local_alias),
        )
        .route(
            "/v1/admin/aliases:local/{source}",
            delete(handlers::admin::delete_local_alias),
        )
        // domains
        .route(
            adm_paths::PATH_LIST_DOMAINS,
            get(handlers::admin::list_domains).post(handlers::admin::add_domain),
        )
        .route(
            adm_paths::PATH_REMOVE_DOMAIN,
            delete(handlers::admin::remove_domain),
        )
        .with_state(state.clone());

    // ── drafts ──────────────────────────────────────────────────────
    let drafts = Router::new()
        .route(
            adm_paths::PATH_LIST_DRAFTS,
            get(mailrs_core_sidestate::families::prefs::list_drafts::<CoreRpcState>)
                .post(mailrs_core_sidestate::families::prefs::save_draft::<CoreRpcState>),
        )
        .route(
            adm_paths::PATH_DELETE_DRAFT,
            delete(mailrs_core_sidestate::families::prefs::delete_draft::<CoreRpcState>),
        )
        .with_state(state.clone());

    // ── signatures ──────────────────────────────────────────────────
    let signatures = Router::new()
        .route(
            adm_paths::PATH_LIST_SIGNATURES,
            post(mailrs_core_sidestate::families::prefs::save_signature::<CoreRpcState>),
        )
        .route(
            adm_paths::PATH_DELETE_SIGNATURE,
            delete(mailrs_core_sidestate::families::prefs::delete_signature::<CoreRpcState>),
        )
        .with_state(state.clone());

    // ── webhooks ─────────────────────────────────────────────────────
    let webhooks = Router::new()
        .route(
            adm_paths::PATH_CREATE_WEBHOOK,
            post(mailrs_core_sidestate::families::admin_state::create_webhook::<CoreRpcState>),
        )
        .route(
            adm_paths::PATH_LIST_WEBHOOKS,
            get(mailrs_core_sidestate::families::admin_state::list_webhooks::<CoreRpcState>),
        )
        .route(
            adm_paths::PATH_DELETE_WEBHOOK,
            delete(mailrs_core_sidestate::families::admin_state::delete_webhook::<CoreRpcState>),
        )
        .with_state(state.clone());

    // ── templates ────────────────────────────────────────────────────
    let templates = Router::new()
        .route(
            adm_paths::PATH_LIST_TEMPLATES,
            get(mailrs_core_sidestate::families::prefs::list_templates::<CoreRpcState>)
                .post(mailrs_core_sidestate::families::prefs::save_template::<CoreRpcState>),
        )
        .route(
            adm_paths::PATH_DELETE_TEMPLATE,
            delete(mailrs_core_sidestate::families::prefs::delete_template::<CoreRpcState>),
        )
        .with_state(state.clone());

    // Authenticated subtree = everything except /v1/healthz + /v1/readyz.
    let authenticated = convo
        .merge(mb)
        .merge(th)
        .merge(super::router_views::view_routes(state.clone()))
        .merge(msg)
        .merge(adm)
        .merge(drafts)
        .merge(signatures)
        .merge(templates)
        .merge(webhooks);
    drop(state);

    // Auth middleware applies only when a secret was configured. Empty
    // secret = dev/local mode, no auth.
    if secret.is_empty() {
        base.merge(authenticated)
    } else {
        let expected = Arc::new(secret);
        let authenticated = authenticated.layer(axum::middleware::from_fn_with_state(
            expected,
            mailrs_core_api::server::auth_middleware,
        ));
        base.merge(authenticated)
    }
}
