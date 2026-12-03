//! Both cores, side by side, each recording which routes it was asked for.
//!
//! Each core gets its own in-process network kevy, because the side-state
//! families live there and two cores writing the same keys would make every
//! side-state comparison compare a store with itself.

use std::collections::BTreeSet;
use std::sync::{Arc, Mutex};

use axum::extract::{MatchedPath, Request, State};
use axum::middleware::Next;
use axum::response::Response;
use mailrs_core_api::client::Client;
#[cfg(feature = "spg")]
use spg_sqlx::SpgPoolExt;

use crate::core_rpc::{CoreRpcState, build_full_router};

/// The SQL store under the core: spg in memory on the spg axis, a
/// PostgreSQL container on the other. The handle keeps the container up.
#[cfg(feature = "spg")]
async fn database() -> (Box<dyn std::any::Any + Send>, crate::pg::BackendPool) {
    const SCHEMA_SQL: &str = include_str!(concat!(
        env!("CARGO_MANIFEST_DIR"),
        "/../../scripts/init-schema.sql"
    ));
    let pool = spg_sqlx::SpgPool::connect_in_memory()
        .await
        .expect("open in-memory spg");
    sqlx::raw_sql(SCHEMA_SQL)
        .execute(&pool)
        .await
        .expect("apply init-schema.sql");
    (Box::new(()), pool)
}

#[cfg(not(feature = "spg"))]
async fn database() -> (Box<dyn std::any::Any + Send>, crate::pg::BackendPool) {
    let (container, pool) = super::super::real_pg_sync::start_pg().await;
    (Box::new(container), pool)
}

/// Route templates a core answered, as its router names them.
pub(super) type Hits = Arc<Mutex<BTreeSet<String>>>;

pub(super) struct Cores {
    pub fastcore_http: String,
    pub pg_core_http: String,
    pub fastcore: Client,
    pub pg_core: Client,
    pub fastcore_hits: Hits,
    pub pg_core_hits: Hits,
    /// The stores behind each, for driving a core directly (its drain).
    pub fastcore_state: Arc<mailrs_fastcore::FastcoreState>,
    pub pg_core_state: Arc<CoreRpcState>,
    // The network kevy each core writes side state to. Held for the whole
    // run: a `mem://` store lives only while something has it open, and a
    // first open racing another can get a store of its own.
    _fastcore_kevy: kevy_client::Connection,
    _pg_core_kevy: kevy_client::Connection,
    _maildir: tempfile::TempDir,
    _fastcore_maildir: tempfile::TempDir,
    _db: Box<dyn std::any::Any + Send>,
}

/// The name both cores go by in `Authentication-Results:`.
pub(super) const AUTHSERV: &str = "mail.contract.test";
pub(super) const FASTCORE_KEVY: &str = "mem://contract-fastcore-side-state";
pub(super) const PG_CORE_KEVY: &str = "mem://contract-pg-core-side-state";

/// Record `METHOD /route` for every call the core answered with success: a
/// 404 or 405 reached the route without exercising what it does.
async fn record(State(hits): State<Hits>, req: Request, next: Next) -> Response {
    let asked = req
        .extensions()
        .get::<MatchedPath>()
        .map(|p| format!("{} {}", req.method(), p.as_str()));
    let res = next.run(req).await;
    if let Some(asked) = asked
        && res.status().is_success()
    {
        hits.lock().expect("hits").insert(asked);
    }
    res
}

async fn serve(router: axum::Router) -> String {
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0")
        .await
        .expect("bind");
    let addr = listener.local_addr().expect("addr");
    tokio::spawn(async move { axum::serve(listener, router).await });
    format!("http://{addr}")
}

pub(super) async fn start() -> Cores {
    start_on(FASTCORE_KEVY, PG_CORE_KEVY).await
}

/// Both cores, each on the network kevy named, so tests running at once do
/// not share side state.
pub(super) async fn start_on(fastcore_url: &str, pg_core_url: &str) -> Cores {
    let fastcore_kevy = kevy_client::Connection::connect(fastcore_url).expect("kevy");
    let pg_core_kevy = kevy_client::Connection::connect(pg_core_url).expect("kevy");
    let maildir = tempfile::tempdir().expect("maildir");

    let store = Arc::new(kevy_embedded::Store::open(kevy_embedded::Config::default()).unwrap());
    let mailbox = mailrs_mailbox_kevy::KevyMailboxStore::new(store);
    // declared at boot in production; the ledger's lookups need its indexes
    mailbox.ensure_ledger_tables().expect("ledger tables");
    let mut fc = mailrs_fastcore::FastcoreState::new(mailbox);
    fc.net_url = Some(fastcore_url.to_string());
    let fastcore_maildir = tempfile::tempdir().expect("maildir");
    fc.maildir_root = fastcore_maildir.path().to_string_lossy().into_owned();
    fc.authserv_id = Some(AUTHSERV.into());
    let fastcore_state = Arc::new(fc);
    let fastcore_hits: Hits = Arc::default();
    let fastcore = serve(
        mailrs_fastcore::build_router(fastcore_state.clone()).route_layer(
            axum::middleware::from_fn_with_state(fastcore_hits.clone(), record),
        ),
    )
    .await;

    let (db, pool) = database().await;
    let state = Arc::new(CoreRpcState {
        #[cfg(feature = "spg")]
        attachment_backlog_lock: Default::default(),
        mailbox: Arc::new(mailrs_mailbox::PgMailboxStore::new(pool.clone())),
        domain: Arc::new(crate::domain_store::DomainStore::new(
            Some(pool.clone()),
            None,
        )),
        pool,
        maildir_root: maildir.path().to_string_lossy().into_owned(),
        net_url: Some(pg_core_url.to_string()),
        event_bus: crate::event_bus::EventBus::new(64),
        authserv_id: Some(AUTHSERV.into()),
    });
    let pg_core_hits: Hits = Arc::default();
    let pg_core = serve(build_full_router(state.clone(), String::new()).route_layer(
        axum::middleware::from_fn_with_state(pg_core_hits.clone(), record),
    ))
    .await;

    Cores {
        fastcore: Client::new(fastcore.clone(), ""),
        fastcore_http: fastcore,
        pg_core: Client::new(pg_core.clone(), ""),
        pg_core_http: pg_core,
        fastcore_hits,
        pg_core_hits,
        fastcore_state,
        pg_core_state: state,
        _fastcore_kevy: fastcore_kevy,
        _pg_core_kevy: pg_core_kevy,
        _maildir: maildir,
        _fastcore_maildir: fastcore_maildir,
        _db: db,
    }
}

/// What two answers disagree on, collected rather than asserted one by one,
/// so a run reports every difference at once.
#[derive(Default)]
pub(super) struct Diffs(pub Vec<String>);

impl Diffs {
    /// Compare two answers to the same call. `ignore` names fields whose
    /// values legitimately differ between the cores (ids each store mints),
    /// matched at any depth.
    pub fn same<T: serde::Serialize>(
        &mut self,
        call: &str,
        fastcore: &T,
        pg_core: &T,
        ignore: &[&str],
    ) {
        let mut a = serde_json::to_value(fastcore).expect("json");
        let mut b = serde_json::to_value(pg_core).expect("json");
        strip(&mut a, ignore);
        strip(&mut b, ignore);
        if a != b {
            self.0
                .push(format!("{call}\n    fastcore: {a}\n    pg-core:  {b}"));
        }
    }

    /// Both cores must answer the call, and alike.
    pub fn both<T: serde::Serialize, E: std::fmt::Display>(
        &mut self,
        call: &str,
        fastcore: Result<T, E>,
        pg_core: Result<T, E>,
        ignore: &[&str],
    ) -> Option<(T, T)> {
        match (fastcore, pg_core) {
            (Ok(a), Ok(b)) => {
                self.same(call, &a, &b, ignore);
                Some((a, b))
            }
            (Err(a), Err(b)) if a.to_string() == b.to_string() => None,
            (a, b) => {
                let say = |r: &Result<T, E>| match r {
                    Ok(_) => "ok".to_string(),
                    Err(e) => format!("error: {e}"),
                };
                self.0.push(format!(
                    "{call}\n    fastcore: {}\n    pg-core:  {}",
                    say(&a),
                    say(&b)
                ));
                None
            }
        }
    }
}

fn strip(v: &mut serde_json::Value, ignore: &[&str]) {
    match v {
        serde_json::Value::Object(map) => {
            map.retain(|k, _| !ignore.contains(&k.as_str()));
            map.values_mut().for_each(|x| strip(x, ignore));
        }
        serde_json::Value::Array(items) => items.iter_mut().for_each(|x| strip(x, ignore)),
        _ => {}
    }
}
