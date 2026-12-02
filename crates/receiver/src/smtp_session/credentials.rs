use mailrs_core::users::UserStore;
use mailrs_core_sidestate::families::mock;

use super::ConnectionContext;

/// verify credentials against users.toml first, then the core's accounts
/// (split topology), then PG accounts table, then LDAP
pub(super) async fn verify_credentials(
    ctx: &ConnectionContext,
    username: &str,
    password: &str,
) -> bool {
    // a mock-domain login is a namespace's sandbox and never an account
    if mock::is_mock(username) {
        return verify_namespace_token(ctx, username, password).await;
    }
    if ctx.users.verify(username, password) {
        return permits_identity(ctx, username, false)
            .await
            .unwrap_or(false);
    }
    if let Some(ref cs) = ctx.credential_store {
        match cs.password_hash(username).await {
            Ok(Some(hash)) => {
                if UserStore::verify_hash(password, &hash) {
                    return true;
                }
            }
            Ok(None) => mailrs_core::users::dummy_verify(password),
            Err(e) => {
                tracing::warn!(error = %e, user = %mailrs_auth_guard::login::loggable_account(username), "submission auth: core lookup failed");
            }
        }
    }
    if let Some(ref ds) = ctx.account_store {
        match ds.password_hash(username).await {
            Ok(Some(hash)) => {
                if UserStore::verify_hash(password, &hash) {
                    return permits_identity(ctx, username, false)
                        .await
                        .unwrap_or(false);
                }
            }
            _ => {
                // constant-time: do dummy argon2 work even when account not found
                mailrs_core::users::dummy_verify(password);
            }
        }
    }
    // try LDAP as last fallback
    if let Some(ref ldap) = ctx.ldap_config {
        return permits_identity(ctx, username, false)
            .await
            .unwrap_or(false)
            && ldap.authenticate(username, password).await;
    }
    false
}

pub(super) async fn permits_identity(
    ctx: &ConnectionContext,
    username: &str,
    require_local: bool,
) -> Result<bool, crate::AccountStoreError> {
    if let Some(store) = &ctx.credential_store {
        return store.permits_identity(username, require_local).await;
    }
    // A standalone receiver still shares the delivery alias table, even
    // when users.toml is its credential authority.
    if let Some(client) = &ctx.spam_lists_client {
        use mailrs_alias_store_net::{AliasStore, NetworkKevyAliasStore};
        let aliases = NetworkKevyAliasStore::new(client.url());
        let username = username.to_owned();
        let reserved = tokio::task::spawn_blocking(move || aliases.receive_only(&username))
            .await
            .map_err(|e| crate::AccountStoreError::Backend(e.to_string()))?
            .map_err(|e| crate::AccountStoreError::Backend(e.to_string()))?;
        if reserved {
            return Ok(false);
        }
    }
    if require_local && let Some(store) = &ctx.account_store {
        return Ok(store.password_hash(username).await?.is_some());
    }
    Ok(!require_local)
}

/// `{namespace}@{mock domain}` with the namespace's SMTP token.
async fn verify_namespace_token(ctx: &ConnectionContext, username: &str, token: &str) -> bool {
    let Some(ns) = sandbox_namespace(username) else {
        return false;
    };
    let Some(client) = ctx.spam_lists_client.clone() else {
        return false;
    };
    let token = token.to_string();
    tokio::task::spawn_blocking(move || {
        client.with_conn(|c| mock::verify_smtp_token(c, &ns, &token).map_err(std::io::Error::other))
    })
    .await
    .is_ok_and(|r| r.unwrap_or(false))
}

/// The namespace a sandbox login names: the bare `{namespace}@{mock domain}`.
pub(super) fn sandbox_namespace(username: &str) -> Option<String> {
    mock::parse(username)
        .filter(|a| a.tag.is_empty())
        .map(|a| a.namespace)
}
