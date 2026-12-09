//! The mailrs-core-api HTTP server over the SQL stores.
//!
//! Wraps `Arc<PgMailboxStore>`, `Arc<DomainStore>` and the rest of this
//! process's state into a `Handler` impl from `mailrs_core_api::server`,
//! mounts the per-method routes, binds `MAILRS_CORE_RPC_ADDR` (default
//! `[::]:3300`) and checks `Authorization: Bearer <MAILRS_CORE_API_SECRET>`
//! on authenticated routes.

mod account_store;
mod fraud_rescan;
pub(crate) mod handlers;
mod hold_store;
mod intake_store;
mod label_store;
mod maintenance_store;
mod message_store;
mod operator_clear;
mod purge_store;
mod router;
mod router_views;
mod screening_replay;
mod search_store;
mod thread_events;
mod thread_store;
// Not re-exported wider than it is: `build_full_router` is `pub(super)` in
// `router.rs`, which already reaches this module and the `tests` submodules
// that call it. A `pub(crate) use` here widens past that and is E0364.
use router::build_full_router;

#[cfg(test)]
mod tests;

use std::sync::Arc;

use mailrs_core_api::server::Handler;
use mailrs_core_api::types::{BackendKind, HealthResponse};

/// Aggregate of all state the core RPC server needs to answer requests.
///
/// Cement passes one of these in to `spawn_core_rpc`. The shape mirrors
/// the future `mailrs-core` binary's state struct.
///
pub struct CoreRpcState {
    /// Serialize attachment backfill steps and operator updates for this embedded catalog.
    #[cfg(feature = "spg")]
    pub(crate) attachment_backlog_lock: tokio::sync::Mutex<()>,
    pub mailbox: Arc<mailrs_mailbox::PgMailboxStore>,
    pub domain: Arc<crate::domain_store::DomainStore>,
    /// Direct pool handle — used by `api_key_store` free functions and
    /// other admin paths that don't go through DomainStore.
    pub pool: crate::pg::BackendPool,
    /// Maildir root — handlers that serve raw bytes look up the file
    /// as `crate::body` lays them out.
    pub maildir_root: String,
    /// Network-kevy URL (`MAILRS_KEVY_URL`) for the SHARED side-state
    /// families (drafts/signatures/templates/webhooks/audit/
    /// contacts/analysis/outbound/groups/api-keys/sieve). The pg-core
    /// serves these from the same network kevy fastcore + webapi use, so
    /// the two cores' side-state routes are byte-identical. `None` when
    /// unset (side-state routes then serve empty).
    pub net_url: Option<String>,
    /// The in-process bus IMAP IDLE listens on; a sent copy filed through
    /// the contract is announced on it, as an arriving message is.
    pub event_bus: crate::event_bus::EventBus,
    /// `MAILRS_HOSTNAME`: an imported message or a sent copy loses any
    /// `Authentication-Results:` naming it before it is filed.
    pub authserv_id: Option<String>,
}

/// Start the Trash purge over this core's store.
pub(crate) fn spawn_trash_purge(state: Arc<CoreRpcState>) {
    handlers::trash::spawn_purge(state.clone());
    mailrs_core_routes::purge::spawn(state.clone());
    handlers::sender_rules::spawn_retention(state);
}

impl mailrs_core_sidestate::NetKevy for CoreRpcState {
    fn net_conn(&self) -> Option<kevy_client::Connection> {
        let url = self.net_url.as_ref()?;
        kevy_client::Connection::connect(url).ok()
    }
}

impl Handler for CoreRpcState {
    async fn healthz(&self) -> HealthResponse {
        HealthResponse {
            version: mailrs_core_api::API_VERSION.into(),
            // the SQL core; `fastcore` sets this to `Kevy`
            backend: BackendKind::Pg,
            // healthz is a liveness probe — process is up.
            ready: true,
            memory: mailrs_core_api::memory::cgroup(),
            spool: Some(self.spool_health()),
            set_aside: Some(self.set_aside().await),
            parsing: Some(mailrs_core_sidestate::parsing::health()),
            // filled in by the shared health routes
            ops_daemon_last_seen_at: None,
        }
    }

    async fn ops_alert(
        &self,
        operators: &mailrs_core_api::method::ops_alert::OpsOperators,
        alert: mailrs_core_api::method::ops_alert::OpsAlertWire,
    ) -> Result<usize, String> {
        mailrs_core_sidestate::families::ops_alerts::submit_for(self, operators, &alert)
    }

    async fn ops_audit(&self, action: &'static str, detail: String) {
        mailrs_core_sidestate::families::audit::by_ops_daemon(self, action, &detail);
    }

    async fn ops_status(&self) -> mailrs_core_api::method::ops::OpsStatusWire {
        let root = mailrs_core::spool::spool_root(&self.maildir_root);
        mailrs_intake::spool::ops_status(std::path::Path::new(&root))
    }

    async fn readyz(&self) -> HealthResponse {
        // Phase 2.6 deep probe: acquire a backend pool connection with a
        // tight 1s timeout + run `SELECT 1`. Failure (timeout / acquire
        // error) flips `ready` to false so the orchestrator routes traffic
        // away. This matches the semantics expected by /api/readiness in
        // the existing webapi.
        let ready = match tokio::time::timeout(
            std::time::Duration::from_millis(1000),
            sqlx::query("SELECT 1").execute(&self.pool),
        )
        .await
        {
            Ok(Ok(_)) => true,
            Ok(Err(e)) => {
                tracing::debug!(error = %e, "readyz: backend ping returned error");
                false
            }
            Err(_) => {
                tracing::debug!("readyz: backend ping timed out (>1s)");
                false
            }
        };
        HealthResponse {
            version: mailrs_core_api::API_VERSION.into(),
            backend: BackendKind::Pg,
            ready,
            memory: mailrs_core_api::memory::cgroup(),
            spool: Some(self.spool_health()),
            // This counter also queries PostgreSQL. Return the failed probe
            // promptly when the pool is unavailable.
            set_aside: if ready {
                Some(self.set_aside().await)
            } else {
                None
            },
            parsing: Some(mailrs_core_sidestate::parsing::health()),
            // filled in by the shared health routes
            ops_daemon_last_seen_at: None,
        }
    }
}

impl CoreRpcState {
    /// What the background loops gave up on.
    async fn set_aside(&self) -> mailrs_core_api::types::SetAsideWire {
        mailrs_core_api::types::SetAsideWire {
            attachment_text: self
                .mailbox
                .attachment_texts_set_aside()
                .await
                .ok()
                .map(|n| n as u64),
            // the fraud backfill runs in the kevy core only
            fraud_backfill: None,
        }
    }

    /// The spool this core drains, as the health probe reports it.
    fn spool_health(&self) -> mailrs_core_api::types::SpoolHealthWire {
        let root = mailrs_core::spool::spool_root(&self.maildir_root);
        let h = mailrs_intake::spool::health(std::path::Path::new(&root));
        mailrs_core_api::types::SpoolHealthWire {
            quarantined: h.quarantined,
            unresolved: h.unresolved,
            oldest_incoming_age_seconds: h.oldest_incoming_age_seconds,
        }
    }
}

/// Spawn the `mailrs-core-api` server on the bind address from env.
///
/// `MAILRS_CORE_RPC_ADDR` (default `[::]:3300`) — listen address.
/// `MAILRS_CORE_API_SECRET` — shared bearer secret for authenticated
/// routes. Required: the process exits when it is unset or blank.
///
/// Returns immediately — the server runs in a background tokio task, and its
/// `JoinHandle` comes back so a caller that has to release
/// something after the last request can wait for the task to end.
pub fn spawn_core_rpc(
    state: Arc<CoreRpcState>,
    shutdown_rx: tokio::sync::watch::Receiver<bool>,
    on_listening: impl FnOnce() + Send + 'static,
) -> tokio::task::JoinHandle<()> {
    let addr = std::env::var("MAILRS_CORE_RPC_ADDR")
        .unwrap_or_else(|_| format!("[::]:{}", mailrs_core_api::DEFAULT_CORE_RPC_PORT));

    let secret = match mailrs_core_api::required_auth_secret() {
        Ok(s) => s,
        Err(e) => {
            tracing::error!("{e}");
            std::process::exit(2);
        }
    };

    let router = build_full_router(state, secret);

    tokio::spawn(async move {
        let listener = match tokio::net::TcpListener::bind(&addr).await {
            Ok(l) => l,
            Err(e) => {
                tracing::error!(error = %e, addr = %addr, "core RPC bind failed");
                return;
            }
        };
        tracing::info!(
            event = "subsystem_started",
            subsystem = "core_rpc",
            addr = %addr,
            "mailrs-core-api server listening"
        );
        on_listening();
        let mut shutdown_rx = shutdown_rx;
        let server = axum::serve(listener, router).with_graceful_shutdown(async move {
            // Drop on `true` — same pattern as the rest of the server.
            let _ = shutdown_rx.changed().await;
        });
        if let Err(e) = server.await {
            tracing::error!(error = %e, "core RPC server exited with error");
        }
    })
}
