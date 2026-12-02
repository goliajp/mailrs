//! The route table — every path the browser and the MCP clients can hit.
//!
//! 789 lines of `.route(...)` split out of `lib.rs` on 2026-08-02. It is
//! built at process start, so a path string that fails to parse panics
//! there rather than on the first request: `the_route_table_can_actually_be_built`
//! exists because 4,483 workspace tests were green while none of them
//! constructed it, and 2.19.0 shipped with the REST API in a restart loop.

use std::sync::Arc;

use crate::*;

mod drafts;
mod mail;
mod masked;
mod mock;
mod notify;
mod rest;
mod rules;
mod shared;

use drafts::*;
use mail::*;
use masked::*;
use mock::*;
use notify::*;
use rest::*;
use rules::*;
use shared::*;

/// Build the axum router. Conversation routes wired (Phase 3.5);
/// auth + rest fill in next loops.
pub fn build_router(state: Arc<WebState>) -> axum::Router {
    let convo = conversation_routes();

    // Phase 12b — all /api/mail/* + BIMI + proxy routes are now
    // fastcore-native (kevy + maildir + external HTTP). Zero spg touch.
    let mail = mail_routes();

    let auth_routes = auth_routes();

    // JMAP: a session, a bearer or agent key, or an app password over
    // HTTP Basic (HTTPS only), which is what mail clients send.
    let jmap = jmap_routes().route_layer(axum::middleware::from_fn_with_state(
        state.clone(),
        handlers::jmap::auth::jmap_auth_middleware,
    ));

    // DAV endpoints: a session, a bearer token, or HTTP Basic, which is
    // the only login calendar clients speak.
    let dav = dav_routes().route_layer(axum::middleware::from_fn_with_state(
        state.clone(),
        handlers::dav_auth::dav_auth_middleware,
    ));

    let admin_routes = admin_routes();

    // session, bearer or agent key, resolved against the network kevy;
    // without one configured nothing authenticates
    let authenticated = convo
        .merge(mail)
        .merge(rule_routes())
        .merge(masked_routes())
        .merge(shared_routes())
        .merge(draft_routes())
        .merge(sender_and_notify_routes())
        .merge(auth_routes)
        .merge(admin_routes)
        .merge(mock_routes())
        // admin gate — 403 unless caller has admin.* permission or is_super.
        // Runs after session_auth (below) so authed user is in Extensions.
        .route_layer(axum::middleware::from_fn_with_state(
            state.clone(),
            handlers::kevy_util::admin_middleware,
        ))
        .route_layer(axum::middleware::from_fn_with_state(
            state.clone(),
            session::session_auth_middleware,
        ));

    // Unauthenticated routes — login + health. login intentionally
    // sits outside session_auth_middleware so a freshly-arrived client
    // (no session yet) can establish one.
    let unauth = unauth_routes();

    // MCP Streamable HTTP surface at /mcp. Runs its own auth
    // middleware (task-local user) so rmcp's session factory sees
    // the caller. Mounted OUTSIDE the REST auth stack because rmcp
    // manages its own Extension shape.
    let mcp = handlers::mcp::mcp_router(state.clone()).route_layer(
        axum::middleware::from_fn_with_state(state.clone(), handlers::mcp::mcp_auth_middleware),
    );

    let app = unauth
        .merge(management_enrollment_routes())
        .merge(management_domain_routes())
        .merge(authenticated)
        .merge(dav)
        .merge(jmap)
        .merge(mcp)
        // an unknown API path is a 404, not the web app's index.html with a
        // 200: a client calling a wrong path otherwise parses HTML and the
        // error it reports names neither the path nor the cause
        .route("/api/{*rest}", axum::routing::any(api_not_found))
        .layer(axum::extract::DefaultBodyLimit::max(
            crate::handlers::send_error::MAX_MULTIPART_BODY,
        ))
        .layer(
            tower_http::trace::TraceLayer::new_for_http()
                // the path only: browsers can only send a WebSocket's or an
                // attachment link's session token in the query, and the
                // default span wrote it into the access log in clear
                .make_span_with(|req: &axum::http::Request<axum::body::Body>| {
                    tracing::info_span!("request", method = %req.method(), path = %loggable_path(req.uri().path()))
                })
                .on_response(
                    tower_http::trace::DefaultOnResponse::new().level(tracing::Level::INFO),
                )
                .on_failure(tower_http::trace::DefaultOnFailure::new().level(tracing::Level::WARN)),
        )
        .with_state(state);

    let static_dir =
        std::env::var("MAILRS_WEB_STATIC_DIR").unwrap_or_else(|_| "/opt/mailrs/web".to_string());
    with_security_headers(with_static_ui(app, &static_dir))
}

/// Serve the React UI from `static_dir` (`MAILRS_WEB_STATIC_DIR`, by
/// default `/opt/mailrs/web` to match the monolith's bind-mount layout).
/// SPA fallback: any non-API path serves index.html so client-side
/// routing works.
pub(crate) fn with_static_ui(mut app: axum::Router, static_dir: &str) -> axum::Router {
    if std::path::Path::new(static_dir).join("index.html").exists() {
        use tower_http::services::{ServeDir, ServeFile};
        let index = format!("{static_dir}/index.html");
        // `/assets/*` is served without the SPA fallback. Those filenames
        // carry a content hash, so a miss means the file is genuinely gone —
        // and answering it with index.html means a 200 whose body is HTML
        // where the browser expected a JS module. It then fails to parse,
        // which surfaces as a lazy-import rejection and the route error
        // boundary: "Something went wrong", with nothing pointing at the
        // real cause. A 404 says what happened (2026-07-30).
        let assets = format!("{static_dir}/assets");
        // index.html answers the root and every client-side route; each
        // answer is one page load, counted for the ops daemon
        // a method router, not a Router: `route_service` panics at start
        // when handed a Router
        let page = axum::routing::any_service(ServeFile::new(index))
            .layer(axum::middleware::from_fn(count_page));
        app = app
            .nest_service("/assets", ServeDir::new(&assets))
            .route_service("/", page.clone())
            .fallback_service(ServeDir::new(static_dir).fallback(page));
        tracing::info!(dir = %static_dir, "webapi serving static UI");
    } else {
        tracing::info!(
            dir = %static_dir,
            "MAILRS_WEB_STATIC_DIR missing index.html — webapi will 404 non-API paths"
        );
    }
    app
}

/// The headers every response carries, unless the handler set its own.
pub fn with_security_headers(app: axum::Router) -> axum::Router {
    // a page's address never leaves for another site with a request it makes
    // or a link it follows: mail pages name threads, and links inside mail
    // lead anywhere. Not `no-referrer`: under it a browser sends `Origin:
    // null` on our own POSTs, which the login and CSRF origin checks refuse

    app.layer(tower_http::set_header::SetResponseHeaderLayer::overriding(
        axum::http::header::REFERRER_POLICY,
        axum::http::HeaderValue::from_static("same-origin"),
    ))
    .layer(tower_http::set_header::SetResponseHeaderLayer::overriding(
        axum::http::header::X_CONTENT_TYPE_OPTIONS,
        axum::http::HeaderValue::from_static("nosniff"),
    ))
    // a response that carries its own policy keeps it: a PDF attachment
    // may be framed by this site
    .layer(
        tower_http::set_header::SetResponseHeaderLayer::if_not_present(
            handlers::csp_report::header(),
            axum::http::HeaderValue::from_static(handlers::csp_report::POLICY),
        ),
    )
    .layer(axum::middleware::map_response(retry_after_when_unavailable))
}

/// A 503 says when to come back. The common one is the core restarting
/// during a deploy, which replays its log for about ten seconds; a client
/// that repeats a read after this long usually gets an answer.
async fn retry_after_when_unavailable(
    mut res: axum::response::Response,
) -> axum::response::Response {
    if res.status() == axum::http::StatusCode::SERVICE_UNAVAILABLE
        && !res.headers().contains_key(axum::http::header::RETRY_AFTER)
    {
        res.headers_mut().insert(
            axum::http::header::RETRY_AFTER,
            axum::http::HeaderValue::from_static("5"),
        );
    }
    res
}

/// Count a page load: a GET answered with index.html, fresh (200) or
/// unchanged since the browser's copy (304).
async fn count_page(
    req: axum::extract::Request,
    next: axum::middleware::Next,
) -> axum::response::Response {
    let get = req.method() == axum::http::Method::GET;
    let user_agent = req
        .headers()
        .get(axum::http::header::USER_AGENT)
        .and_then(|v| v.to_str().ok())
        .map(str::to_string);
    let res = next.run(req).await;
    let status = res.status();
    if get
        && (status == axum::http::StatusCode::OK || status == axum::http::StatusCode::NOT_MODIFIED)
    {
        handlers::csp_tally::page_served(user_agent.as_deref());
    }
    res
}

async fn api_not_found(uri: axum::http::Uri) -> impl axum::response::IntoResponse {
    (
        axum::http::StatusCode::NOT_FOUND,
        axum::Json(serde_json::json!({ "error": format!("no API route {}", uri.path()) })),
    )
}

/// The path as the access log writes it. An inline image is served to
/// whoever holds its URL, so its id is the credential and stays out of
/// the log.
fn loggable_path(path: &str) -> &str {
    if path.starts_with("/api/mail/inline/") {
        return "/api/mail/inline/{id}";
    }
    path
}

#[cfg(test)]
mod tests {
    use tower::ServiceExt;

    use crate::handlers::csp_tally;

    fn served(class: &str) -> u64 {
        csp_tally::beat()
            .pages_served
            .get(class)
            .copied()
            .unwrap_or(0)
    }

    /// The root and client-side routes are page loads; a hashed asset, a
    /// missing asset and a file beside index.html are not.
    #[tokio::test]
    async fn only_index_html_answers_count_as_pages() {
        let dir = tempfile::tempdir().expect("tempdir");
        std::fs::write(dir.path().join("index.html"), "<html></html>").expect("index");
        std::fs::write(dir.path().join("manifest.json"), "{}").expect("manifest");
        std::fs::create_dir(dir.path().join("assets")).expect("assets");
        std::fs::write(dir.path().join("assets/a.js"), "x").expect("asset");
        let app = super::with_static_ui(
            axum::Router::new(),
            dir.path().to_str().expect("utf-8 path"),
        );
        // a class no other test in this binary sends, so they cannot move it
        let ua = "Mozilla/5.0 (Linux; Android 14; wv) Mobile";
        for (path, status, counted) in [
            ("/", 200, 1),
            ("/mail/thread/42", 200, 1),
            ("/assets/a.js", 200, 0),
            ("/assets/gone.js", 404, 0),
            ("/manifest.json", 200, 0),
        ] {
            let before = served("android-webview");
            let res = app
                .clone()
                .oneshot(
                    axum::http::Request::get(path)
                        .header("user-agent", ua)
                        .body(axum::body::Body::empty())
                        .expect("request"),
                )
                .await
                .expect("response");
            assert_eq!(res.status().as_u16(), status, "{path}");
            assert_eq!(served("android-webview") - before, counted, "{path}");
        }
    }
}
