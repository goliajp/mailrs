//! Routes that act on the signed-in session itself, and the reset-code
//! admin route.

use std::sync::Arc;

use crate::*;

/// Session-scoped auth: the routes that need a session to already exist.
pub(in crate::router) fn auth_routes() -> axum::Router<Arc<WebState>> {
    use crate::handlers;
    use axum::routing::{get, post};

    axum::Router::new()
        .route("/api/auth/me", get(handlers::auth::auth_me))
        .route("/api/auth/logout", post(handlers::auth::logout))
        .route(
            "/api/auth/confirm",
            get(crate::session::confirm::status).post(crate::session::confirm::confirm),
        )
        .route(
            "/api/auth/change-password",
            post(handlers::auth::change_password),
        )
        .route("/api/auth/verify", post(handlers::auth::verify_credentials))
        .route("/api/auth/verify-totp", post(handlers::auth::verify_totp))
        // OIDC provider consent screen. Auth-required and correctly so:
        // `authorize` takes an `AuthedUser`, because consenting on behalf
        // of an account requires being signed in to it.
        //
        // The three sign-*in* starts that used to sit here do not, and are
        // now next to the callback in the unauthenticated router — see the
        // note there.
        .route("/oauth/authorize", get(handlers::oidc::authorize))
}

/// The admin surface, behind `admin_middleware`.
pub(in crate::router) fn admin_routes() -> axum::Router<Arc<WebState>> {
    use crate::handlers;
    use axum::routing::get;

    axum::Router::new().route(
        "/api/reset-codes/{address}",
        get(handlers::reset_code::status).post(handlers::reset_code::issue),
    )
}
