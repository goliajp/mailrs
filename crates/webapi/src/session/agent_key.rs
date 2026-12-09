//! Agent API keys: an `mk_` bearer key resolved to its owner and scopes.

use mailrs_core_api::method::admin::AccountIdentity;
use serde::Deserialize;

use super::AgentAuth;

#[derive(Debug, Deserialize)]
struct AgentKeyIndex {
    identity: Option<AccountIdentity>,
    credential_id: Option<uuid::Uuid>,
    user: String,
    id: i64,
}

/// An empty or missing scope list refuses authentication. Successful key
/// requests must also satisfy `scopes::agent_scopes_allow` for the route.
#[derive(Debug, Deserialize)]
struct AgentKeyRecord {
    identity: Option<AccountIdentity>,
    expires_at: Option<chrono::DateTime<chrono::Utc>>,
    credential_id: Option<uuid::Uuid>,
    #[serde(default)]
    scopes: Vec<String>,
}

/// Resolve an `mk_` bearer key to its owning account + scopes, or
/// `None` if the key is unknown or its record was deleted (revoked).
/// Emits a debug-level reason on every rejection branch so a 401 in
/// prod is diagnosable from logs (`agent_key_miss` /
/// `agent_key_legacy_index` / `agent_key_revoked`).
pub(super) async fn resolve_agent_key(token: String) -> Option<AgentAuth> {
    resolve_agent_index(crate::agent_key_index::index_key(&token), true).await
}

pub(super) async fn resolve_agent_index(index_key: String, record_use: bool) -> Option<AgentAuth> {
    // Pooled: this ran on every request carrying an `mk_` key and opened a
    // TCP connection each time. `crate::kevy_pool` keeps eight and hands one
    // out; the URL lives in the pool, so it is no longer threaded in here.
    tokio::task::spawn_blocking(move || -> std::io::Result<Option<AgentAuth>> {
        crate::kevy_pool::with_conn(move |client| {
            let Some(raw) = client.get(index_key.as_bytes())? else {
                tracing::debug!(reason = "agent_key_miss", "agent key rejected");
                return Ok(None);
            };
            let index = match serde_json::from_slice::<AgentKeyIndex>(&raw) {
                Ok(i) => i,
                Err(_) => {
                    // legacy index format (bare id, pre user-mapping) —
                    // cannot resolve an owner, treat as invalid;
                    // re-creating the key migrates it
                    tracing::debug!(reason = "agent_key_legacy_index", "agent key rejected");
                    return Ok(None);
                }
            };
            // revocation check: the key is valid only while its record is
            // still present in the owner's hash (delete_agent_key removes it)
            let hash_key = mailrs_core_sidestate::keys::credentials::agent_keys_key(&index.user);
            let Some(record) =
                client.hget(hash_key.as_bytes(), index.id.to_string().as_bytes())?
            else {
                tracing::debug!(reason = "agent_key_revoked", user = %index.user, "agent key rejected");
                return Ok(None);
            };
            let Ok(record) = serde_json::from_slice::<AgentKeyRecord>(&record) else {
                tracing::warn!(reason = "agent_key_invalid_record", id = index.id, "agent key rejected");
                return Ok(None);
            };
            if index.identity != record.identity || record.credential_id != index.credential_id {
                tracing::warn!(reason = "agent_key_binding_mismatch", id = index.id, "agent key rejected");
                return Ok(None);
            }
            let now = chrono::Utc::now();
            if record.expires_at.is_some_and(|expiry| now >= expiry) {
                tracing::debug!(reason = "agent_key_expired", id = index.id, "agent key rejected");
                return Ok(None);
            }
            let scopes = record.scopes;
            // a key must say what it may do; one with no scope (made before
            // scopes were required) authenticates nobody, here or over MCP,
            // where no scope would otherwise read as a browser session
            if scopes.is_empty() {
                tracing::warn!(reason = "agent_key_unscoped", user = %index.user, id = index.id, "agent key rejected");
                return Ok(None);
            }
            if record_use && let Err(e) = crate::agent_key_usage::note_use(client, &index.user, index.id, now.timestamp()) {
                tracing::warn!(error = %e, user = %index.user, "agent key use not recorded");
            }
            Ok(Some(AgentAuth {
                identity: index.identity,
                user: index.user,
                scopes,
                key_id: Some(index.id),
                session: None,
            }))
        })
    })
    .await
    .ok()?
    .ok()?
}

#[cfg(test)]
mod tests {
    use super::AgentKeyIndex;

    #[test]
    fn agent_key_index_parses_user_and_id() {
        let raw = br#"{"user":"lihao@golia.jp","id":3}"#;
        let idx: AgentKeyIndex = serde_json::from_slice(raw).unwrap();
        assert_eq!(idx.user, "lihao@golia.jp");
        assert_eq!(idx.id, 3);
    }

    #[test]
    fn agent_key_index_rejects_legacy_bare_id() {
        // pre user-mapping index stored the bare id — must fail to parse
        // so the middleware treats the key as invalid instead of panicking
        assert!(serde_json::from_slice::<AgentKeyIndex>(b"7").is_err());
    }
}
