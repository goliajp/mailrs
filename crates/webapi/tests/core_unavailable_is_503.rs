//! While the core is restarting — refusing connections as it replays its
//! log during a deploy — webapi answers 503 with `Retry-After`, not 500:
//! nothing is wrong with the request, and a read repeated shortly will work.

use std::sync::Arc;

use axum::body::Body;
use axum::http::{Request, header};
use tower::ServiceExt;

#[tokio::test]
async fn an_unreachable_core_is_a_503_with_retry_after() {
    let state = Arc::new(mailrs_webapi::WebState {
        // nothing listens here: every call to the core is refused
        core: Arc::new(mailrs_core_api::client::Client::new(
            "http://127.0.0.1:1",
            "test-secret",
        )),
        bind_addr: "127.0.0.1:0".into(),
        event_bus: std::sync::OnceLock::new(),
        trace_bus: std::sync::OnceLock::new(),
        receiver_stats: Arc::new(mailrs_webapi::handlers::smtp_monitor::StatsCache::default()),
        started_at: std::time::Instant::now(),
        llm_config: None,
        metrics_token: None,
    });
    // A domain selection must be rejected before either bulk write reaches the core.
    for params in [
        "domains=example.test",
        "folder=Inbox&domains=example.test",
        "quarantined=true&domains=example.test",
    ] {
        let uri = format!("/api/conversations/mark-all-read?{params}")
            .parse()
            .unwrap();
        let result = mailrs_webapi::handlers::conversation_verbs::mark_all_read(
            axum::extract::State(state.clone()),
            axum::Extension(mailrs_webapi::handlers::conversations::AuthedUser(
                "a@example.test".into(),
            )),
            axum::extract::Query::try_from_uri(&uri).unwrap(),
            axum::extract::Query::try_from_uri(&uri).unwrap(),
        )
        .await;
        assert_eq!(
            result.unwrap_err(),
            axum::http::StatusCode::UNPROCESSABLE_ENTITY
        );
    }
    let recovery = mailrs_webapi::handlers::auth_recovery::get_recovery_email(
        axum::extract::State(state.clone()),
        axum::Extension(mailrs_webapi::handlers::conversations::AuthedUser(
            "a@example.test".into(),
        )),
    )
    .await;
    assert_eq!(
        recovery.unwrap_err(),
        axum::http::StatusCode::SERVICE_UNAVAILABLE
    );
    let res = mailrs_webapi::build_router(state)
        .oneshot(
            Request::post("/api/auth/login")
                .header(header::CONTENT_TYPE, "application/json")
                .body(Body::from(
                    r#"{"address":"a@example.test","password":"pw"}"#,
                ))
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(res.status(), 503);
    assert_eq!(
        res.headers()
            .get(header::RETRY_AFTER)
            .and_then(|v| v.to_str().ok()),
        Some("5")
    );
}
