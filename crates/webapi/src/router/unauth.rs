//! The surface reachable without a session.

use std::sync::Arc;

use axum::extract::DefaultBodyLimit;

use crate::*;

/// Reachable without a session: health, login, the OIDC endpoints and
/// the external-login callback. `login` sits outside `session_auth`
/// because a freshly-arrived client has no session to check.
pub(in crate::router) fn unauth_routes() -> axum::Router<Arc<WebState>> {
    use crate::handlers;
    use axum::routing::{get, post};

    axum::Router::new()
        .route("/_health", get(crate::health::health_handler))
        .route("/api/health", get(crate::health::health_handler))
        .route("/api/readiness", get(crate::health::readiness_handler))
        .route("/api/status", get(crate::health::status_handler))
        .route("/api/auth/login", post(handlers::auth::login))
        // a browser reports on its own, with no session token to check
        .route("/api/csp-report", post(handlers::csp_report::receive))
        .route(
            "/api/auth/password-reset",
            post(handlers::password_reset::reset),
        )
        .route(
            "/api/auth/oidc/config",
            get(handlers::complete::oidc_config),
        )
        .route(
            "/api/auth/forgot-password",
            post(handlers::complete::forgot_password),
        )
        .route(
            "/api/auth/reset-password",
            post(handlers::complete::reset_password),
        )
        // WS upgrade: auth is inside the handler, read from the session
        // cookie the browser sends on a same-origin upgrade.
        .route("/api/events", get(handlers::events::ws_events))
        // The SMTP monitor checks its installation administrator cookie at upgrade
        // and while forwarding trace events.
        .route(
            "/api/events/smtp",
            get(handlers::smtp_monitor::ws_smtp_trace),
        )
        // Prometheus: bearer `MAILRS_METRICS_TOKEN`, 404 when unset.
        .route("/metrics", get(handlers::metrics::prometheus_metrics))
        // Public-key lookup by address — unauth (used by any correspondent).
        .route(
            "/api/keys/{address}/pgp",
            get(handlers::keys::get_public_pgp_key),
        )
        .route(
            "/api/keys/{address}/smime",
            get(handlers::keys::get_public_smime_key),
        )
        // Autodiscover / autoconfig / mta-sts (unauth).
        .route(
            "/autodiscover/autodiscover.xml",
            get(handlers::autodiscover::autodiscover_outlook)
                .post(handlers::autodiscover::autodiscover_outlook_post)
                .layer(DefaultBodyLimit::max(65536)),
        )
        .route(
            "/Autodiscover/Autodiscover.xml",
            get(handlers::autodiscover::autodiscover_outlook)
                .post(handlers::autodiscover::autodiscover_outlook_post)
                .layer(DefaultBodyLimit::max(65536)),
        )
        .route(
            "/.well-known/autoconfig/mail/config-v1.1.xml",
            get(handlers::autodiscover::autoconfig_mozilla),
        )
        .route(
            // The second path Thunderbird probes, at
            // `autoconfig.<domain>/mail/config-v1.1.xml`. The monolith
            // served both; this lane served only the well-known one, so
            // auto-setup failed for anyone whose client tried the
            // subdomain first.
            "/mail/config-v1.1.xml",
            get(handlers::autodiscover::autoconfig_mozilla),
        )
        .route(
            "/.well-known/apple-mobileconfig",
            get(handlers::autodiscover::apple_mobileconfig),
        )
        .route(
            "/.well-known/mta-sts.txt",
            get(handlers::autodiscover::mta_sts_policy),
        )
        // OIDC discovery + JWKS + provider endpoints (unauth).
        .route(
            "/.well-known/openid-configuration",
            get(handlers::oidc::openid_configuration),
        )
        .route("/.well-known/jwks.json", get(handlers::oidc::jwks))
        .route("/oauth/token", post(handlers::oidc::token))
        .route("/oauth/userinfo", get(handlers::oidc::userinfo))
        // External IdP sign-in. Every step is unauthenticated, because
        // signing in is what happens before there is a session.
        //
        // Until 2026-08-01 the first three sat in `auth_routes` and
        // answered 401, so the flow could not begin: the login page asks
        // `external-providers` which buttons to draw and got 401, whose
        // empty body the page's `.catch` made indistinguishable from "no
        // provider is configured" — so no button was ever drawn, and the
        // callback below, correctly public all along, was unreachable.
        // `list_providers` even documents itself as "unauthenticated on
        // purpose"; the wiring simply disagreed with it.
        .route(
            "/api/auth/external-providers",
            get(handlers::external_login::list_providers),
        )
        .route(
            "/api/auth/external/{provider}",
            get(handlers::external_login::start),
        )
        .route("/api/auth/oidc/login", get(handlers::oidc::oidc_login))
        .route(
            // The relying-party callback. Was a stub that rendered the
            // authorization code into an HTML page and stopped.
            "/api/auth/oidc/callback",
            get(handlers::external_login::callback),
        )
        // DAV well-known redirects (unauth — DAV spec allows anonymous discovery).
        .route(
            "/.well-known/caldav",
            get(handlers::dav::well_known_caldav).fallback(handlers::dav::discover_method),
        )
        .route(
            "/.well-known/carddav",
            get(handlers::dav::well_known_carddav).fallback(handlers::dav::discover_method),
        )
}
