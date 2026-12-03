//! Accounts, aliases and email-group members, merged into the admin
//! surface by `rest.rs`.

use std::sync::Arc;

use crate::*;

pub(super) fn directory_routes() -> axum::Router<Arc<WebState>> {
    use crate::handlers::admin;
    use axum::routing::get;

    axum::Router::new().route(
        "/api/admin/accounts/{address}/overrides",
        get(admin::get_account_overrides).put(admin::set_account_overrides),
    )
}
