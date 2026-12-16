//! JMAP, CalDAV and CardDAV.

use std::sync::Arc;

use axum::extract::DefaultBodyLimit;

use crate::*;

/// JMAP.
pub(in crate::router) fn jmap_routes() -> axum::Router<Arc<WebState>> {
    use crate::handlers::jmap;
    use axum::routing::{get, post};

    axum::Router::new()
        .route("/.well-known/jmap", get(jmap::session))
        .route(
            "/jmap",
            post(jmap::api).layer(DefaultBodyLimit::max(jmap::MAX_SIZE_REQUEST + 1)),
        )
        // Fastmail's own paths, which password managers that make masked
        // addresses call directly instead of following the session's
        // apiUrl; they do not follow the /.well-known redirect either
        .route("/jmap/session", get(jmap::session))
        .route(
            "/jmap/api/",
            post(jmap::api).layer(DefaultBodyLimit::max(jmap::MAX_SIZE_REQUEST + 1)),
        )
        .route("/jmap/eventsource/", get(jmap::eventsource))
        .route("/jmap/ws/", get(jmap::websocket))
        .route(
            "/jmap/upload/{account}/",
            post(jmap::upload).layer(DefaultBodyLimit::max(jmap::MAX_SIZE_UPLOAD + 1)),
        )
        .route(
            "/jmap/download/{account}/{blob}/{name}",
            get(jmap::download),
        )
}

/// CalDAV and CardDAV.
pub(in crate::router) fn dav_routes() -> axum::Router<Arc<WebState>> {
    use crate::handlers;
    use axum::routing::any;

    // one handler for the whole tree: `mailrs_dav::dispatch` routes by path
    // and method, including PROPFIND and REPORT, which axum cannot name
    axum::Router::new()
        .route("/dav", any(handlers::dav::dav))
        .route("/dav/", any(handlers::dav::dav))
        .route("/dav/{*path}", any(handlers::dav::dav))
}
