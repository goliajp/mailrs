//! Axum-based server scaffolding for the mailrs-core-api wire surface.
//!
//! Provides:
//! - `auth_middleware` — validates `Authorization: Bearer <secret>` header
//! - `base_router` — `/v1/healthz` + `/v1/readyz` mounted, ready for the
//!   backend (core or fastcore) to add its per-method routes
//!
//! Stub — full router + per-method handlers in subsequent loops
//! (checklist 1.13).

use std::sync::Arc;

use axum::{
    Json, Router,
    extract::{Request, State},
    http::StatusCode,
    middleware::Next,
    response::Response,
    routing::get,
};

use crate::method::ops::OpsStatusWire;
use crate::method::ops_alert::{OpsAlertWire, OpsConfig, OpsOperators};
use crate::types::HealthResponse;

mod ops;
mod thread_events;
pub use thread_events::{ThreadEventHit, ThreadEventSink, thread_events};

/// Trait the backend implements to host a `mailrs-core-api` server.
///
/// `core` (PG-backed) and `fastcore` (KV-backed) each impl this with
/// their own concrete store inside.
///
/// Edition 2024 native async-in-trait — no `async-trait` dep needed.
pub trait Handler: Send + Sync + 'static {
    /// Reports backend kind + readiness for the /healthz probe.
    fn healthz(&self) -> impl std::future::Future<Output = HealthResponse> + Send;

    /// Deeper readiness probe — verifies the backend pool is open.
    fn readyz(&self) -> impl std::future::Future<Output = HealthResponse> + Send;

    /// What the ops daemon reads: drain progress and quarantine records.
    fn ops_status(&self) -> impl std::future::Future<Output = OpsStatusWire> + Send;

    /// Queue `alert` as mail from `operators.from` to each of
    /// `operators.to`; the number of jobs queued.
    fn ops_alert(
        &self,
        operators: &OpsOperators,
        alert: OpsAlertWire,
    ) -> impl std::future::Future<Output = Result<usize, String>> + Send;

    /// Write one line to the audit log with the ops daemon as the actor: a
    /// refused call to its route, or its first read after it started.
    fn ops_audit(
        &self,
        action: &'static str,
        detail: String,
    ) -> impl std::future::Future<Output = ()> + Send;
}

/// Build the base router: healthz/readyz (no auth) and the ops daemon's
/// routes (see [`crate::method::ops`] and [`crate::method::ops_alert`]),
/// configured from the environment.
pub fn base_router<H: Handler>(handler: Arc<H>) -> Router {
    base_router_with_ops(handler, OpsConfig::from_env())
}

pub fn base_router_with_ops<H: Handler>(handler: Arc<H>, cfg: OpsConfig) -> Router {
    let ops_state = Arc::new(ops::Ops {
        handler: handler.clone(),
        cfg,
        http: reqwest::Client::new(),
        last_seen: std::sync::atomic::AtomicI64::new(0),
    });
    let ops_route = Router::new()
        .route(crate::method::ops::PATH_OPS_STATUS, get(ops::status::<H>))
        .route(
            crate::method::ops::PATH_OPS_RELAY,
            axum::routing::post(ops::relay::<H>).layer(axum::extract::DefaultBodyLimit::max(
                mailrs_ops_report::wire::MAX_REPORT_BYTES,
            )),
        )
        .route(
            crate::method::ops_alert::PATH_OPS_ALERTS,
            axum::routing::post(ops::alert::<H>).layer(axum::extract::DefaultBodyLimit::max(
                mailrs_ops_report::wire::MAX_REPORT_BYTES,
            )),
        )
        .with_state(ops_state.clone());
    let health_route = Router::new()
        .route(
            crate::method::health::PATH_HEALTHZ,
            get(healthz_handler::<H>),
        )
        .route(crate::method::health::PATH_READYZ, get(readyz_handler::<H>))
        .with_state(ops_state);
    health_route.merge(ops_route)
}

async fn healthz_handler<H: Handler>(State(ops): State<Arc<ops::Ops<H>>>) -> Json<HealthResponse> {
    let mut h = ops.handler.healthz().await;
    h.ops_daemon_last_seen_at = ops.last_seen();
    Json(h)
}

async fn readyz_handler<H: Handler>(State(ops): State<Arc<ops::Ops<H>>>) -> Json<HealthResponse> {
    let mut h = ops.handler.readyz().await;
    h.ops_daemon_last_seen_at = ops.last_seen();
    Json(h)
}

/// Bearer-auth middleware to wrap authenticated route subtrees.
///
/// Caller passes the expected secret via `Arc<String>` (loaded from
/// `MAILRS_CORE_API_SECRET` env at boot).
pub async fn auth_middleware(
    State(expected_secret): State<Arc<String>>,
    req: Request,
    next: Next,
) -> Result<Response, StatusCode> {
    let header = req
        .headers()
        .get(axum::http::header::AUTHORIZATION)
        .and_then(|h| h.to_str().ok())
        .and_then(|s| s.strip_prefix("Bearer "));
    match header {
        Some(token) if token == expected_secret.as_str() => Ok(next.run(req).await),
        _ => Err(StatusCode::UNAUTHORIZED),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::method::ops::{DrainProgressWire, OpsAuth};
    use crate::types::BackendKind;
    use sha2::Digest;
    use tower::ServiceExt;

    #[derive(Default)]
    struct Core(std::sync::Mutex<Vec<&'static str>>);

    fn health() -> HealthResponse {
        HealthResponse {
            version: "v1".into(),
            backend: BackendKind::Kevy,
            ready: true,
            memory: None,
            spool: None,
            set_aside: None,
            parsing: None,
            ops_daemon_last_seen_at: None,
        }
    }

    impl Handler for Core {
        async fn healthz(&self) -> HealthResponse {
            health()
        }
        async fn readyz(&self) -> HealthResponse {
            health()
        }
        async fn ops_status(&self) -> OpsStatusWire {
            OpsStatusWire {
                build: mailrs_ops_report::build::build(),
                fetch_starts_witnessed: 0,
                drain: DrainProgressWire {
                    ticks: 0,
                    delivered: 0,
                    last_tick_at: None,
                },
                quarantined_total: 0,
                quarantined: vec![],
                missing_files: None,
            }
        }
        async fn ops_audit(&self, action: &'static str, _detail: String) {
            self.0.lock().unwrap().push(action);
        }
        async fn ops_alert(
            &self,
            operators: &OpsOperators,
            _alert: OpsAlertWire,
        ) -> Result<usize, String> {
            Ok(operators.to.len())
        }
    }

    fn with_status(auth: OpsAuth) -> OpsConfig {
        OpsConfig {
            status: auth,
            ..OpsConfig::open()
        }
    }

    async fn status(core: &Arc<Core>, auth: OpsAuth, bearer: Option<&str>, first: bool) -> u16 {
        let mut req = axum::http::Request::get(crate::method::ops::PATH_OPS_STATUS);
        if let Some(b) = bearer {
            req = req.header("authorization", format!("Bearer {b}"));
        }
        if first {
            req = req.header(crate::method::ops::FIRST_READ_HEADER, "1");
        }
        base_router_with_ops(core.clone(), with_status(auth))
            .oneshot(req.body(axum::body::Body::empty()).unwrap())
            .await
            .unwrap()
            .status()
            .as_u16()
    }

    /// The daemon's token opens the route; the core's own secret, another
    /// token or none do not, and a deployment without the hash is closed.
    /// Each refusal is audited, and of the successful reads only the first
    /// after the daemon started.
    #[tokio::test]
    async fn the_ops_route_takes_only_the_daemon_token() {
        let core = Arc::new(Core::default());
        let hash = hex::encode(sha2::Sha256::digest(b"daemon-token"));
        let by_token = || OpsAuth::TokenSha256(hash.clone());
        assert_eq!(
            status(&core, by_token(), Some("daemon-token"), true).await,
            200
        );
        assert_eq!(
            status(&core, by_token(), Some("daemon-token"), false).await,
            200
        );
        assert_eq!(
            status(&core, by_token(), Some("core-secret"), false).await,
            401
        );
        assert_eq!(status(&core, by_token(), None, false).await, 401);
        assert_eq!(
            status(&core, OpsAuth::Closed, Some("daemon-token"), false).await,
            401
        );
        assert_eq!(status(&core, OpsAuth::Open, None, false).await, 200);
        assert_eq!(
            *core.0.lock().unwrap(),
            [
                "ops.status.first_read",
                "ops.status.refused",
                "ops.status.refused",
                "ops.status.refused"
            ]
        );
    }

    /// The health answer carries when the daemon last read the core: not
    /// before any read, not after a refused one, and set by one let through.
    #[tokio::test]
    async fn health_tells_when_the_daemon_last_read_the_core() {
        let hash = hex::encode(sha2::Sha256::digest(b"daemon-token"));
        let router = base_router_with_ops(
            Arc::new(Core::default()),
            with_status(OpsAuth::TokenSha256(hash)),
        );
        let call = |path: &'static str, bearer: Option<&'static str>| {
            let router = router.clone();
            async move {
                let mut req = axum::http::Request::get(path);
                if let Some(b) = bearer {
                    req = req.header("authorization", format!("Bearer {b}"));
                }
                let resp = router
                    .oneshot(req.body(axum::body::Body::empty()).unwrap())
                    .await
                    .unwrap();
                let status = resp.status().as_u16();
                let body = axum::body::to_bytes(resp.into_body(), 1 << 20)
                    .await
                    .unwrap();
                (status, body)
            }
        };
        let seen = || async {
            let mut out = Vec::new();
            for path in [
                crate::method::health::PATH_HEALTHZ,
                crate::method::health::PATH_READYZ,
            ] {
                let (_, body) = call(path, None).await;
                let h: HealthResponse = serde_json::from_slice(&body).unwrap();
                out.push(h.ops_daemon_last_seen_at);
            }
            out
        };
        assert_eq!(seen().await, [None, None]);
        let (refused, _) = call(crate::method::ops::PATH_OPS_STATUS, Some("wrong")).await;
        assert_eq!(refused, 401);
        assert_eq!(seen().await, [None, None]);
        let before = mailrs_ops_report::build::now();
        let (read, _) = call(crate::method::ops::PATH_OPS_STATUS, Some("daemon-token")).await;
        assert_eq!(read, 200);
        for at in seen().await {
            let at = at.expect("set by the read");
            assert!(
                at >= before && at <= mailrs_ops_report::build::now(),
                "{at}"
            );
        }
    }

    async fn relay(body: serde_json::Value) -> u16 {
        let req = axum::http::Request::post(crate::method::ops::PATH_OPS_RELAY)
            .body(axum::body::Body::from(body.to_string()))
            .unwrap();
        base_router_with_ops(Arc::new(Core::default()), OpsConfig::open())
            .oneshot(req)
            .await
            .unwrap()
            .status()
            .as_u16()
    }

    /// Only fetch's reports are relayed, and each start is counted as it
    /// passes, whether or not the daemon can take it.
    #[tokio::test]
    async fn the_relay_carries_fetch_reports_only_and_counts_its_starts() {
        let before = crate::method::ops::fetch_starts_witnessed();
        let start = serde_json::json!({"process": "fetch", "kind": "start"});
        assert_eq!(relay(start).await, 503, "no daemon configured");
        assert_eq!(crate::method::ops::fetch_starts_witnessed(), before + 1);
        let other = serde_json::json!({"process": "receiver", "kind": "start"});
        assert_eq!(relay(other).await, 403);
        assert_eq!(crate::method::ops::fetch_starts_witnessed(), before + 1);
    }
}
