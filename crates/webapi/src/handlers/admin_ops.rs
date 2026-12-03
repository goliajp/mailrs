//! Operational surfaces: DNS checks, maildir reconciliation, the
//! suppression list, RBL and reputation, cache flush, spam stats.

use std::sync::Arc;

use axum::{
    Json,
    extract::{Extension, Path, State},
    http::StatusCode,
};
use mailrs_core_api::method::admin as wire;

use crate::WebState;
use crate::handlers::admin::*;
use crate::handlers::kevy_util::with_kevy;
use crate::handlers::management_login::ManagementAdministrator;

mod domain_check;
pub(crate) use domain_check::check_domain_dns;

/// POST /api/admin/webhook-subscriptions
pub async fn create_webhook(
    State(state): State<Arc<WebState>>,
    Extension(operator): Extension<ManagementAdministrator>,
    Json(req): Json<wire::CreateWebhookRequest>,
) -> Result<impl axum::response::IntoResponse, StatusCode> {
    // a subscription to a name nothing raises would never fire
    if !mailrs_core_api::webhook_events::is_known(&req.event_type) {
        return Err(StatusCode::BAD_REQUEST);
    }
    let address = req.account_address.to_ascii_lowercase();
    if !state
        .core
        .login_principal(&address)
        .await
        .map_err(map_err)?
        .active
    {
        return Err(StatusCode::NOT_FOUND);
    }
    let target = address.clone();
    super::audit::record_required(
        &operator.id,
        "webhook.create.requested",
        &address,
        &req.event_type,
    )?;
    let w = with_kevy(move |c| {
        mailrs_core_sidestate::families::webhooks::create(
            c,
            mailrs_core_sidestate::families::webhooks::NewWebhook {
                account_address: target,
                url: req.url,
                event_type: req.event_type,
                filter_sender: req.filter_sender,
                filter_thread_id: req.filter_thread_id,
            },
        )
    })?;
    super::audit::record(
        &operator.id,
        "webhook.create",
        &address,
        &format!("id={}", w.id),
    );
    Ok((
        [(axum::http::header::CACHE_CONTROL, "no-store")],
        Json(wire::CreateWebhookResponse {
            id: w.id,
            signing_secret: w.signing_secret,
        }),
    ))
}

/// GET /api/admin/accounts/{address}/webhook-subscriptions
pub async fn list_webhooks(
    State(_state): State<Arc<WebState>>,
    Extension(_operator): Extension<ManagementAdministrator>,
    axum::extract::Path(address): axum::extract::Path<String>,
) -> Result<Json<wire::WebhookListResponse>, StatusCode> {
    let mut rows =
        with_kevy(|db| mailrs_core_sidestate::families::webhooks::inventory(db, &address))?;
    for item in &mut rows.items {
        item.url = reqwest::Url::parse(&item.url)
            .ok()
            .filter(|u| matches!(u.scheme(), "https" | "http"))
            .map(|u| u.origin().ascii_serialization())
            .unwrap_or_default();
    }
    Ok(Json(rows))
}

/// DELETE /api/admin/webhook-subscriptions/{id}
pub async fn delete_webhook(
    State(_state): State<Arc<WebState>>,
    Extension(operator): Extension<ManagementAdministrator>,
    axum::extract::Path(id): axum::extract::Path<i64>,
) -> Result<StatusCode, StatusCode> {
    super::audit::record_required(
        &operator.id,
        "webhook.delete.requested",
        &id.to_string(),
        "",
    )?;
    let removed = with_kevy(move |c| mailrs_core_sidestate::families::webhooks::delete(c, id))?;
    let id_str = id.to_string();
    match removed {
        true => {
            super::audit::record(&operator.id, "webhook.delete", &id_str, "");
            Ok(StatusCode::NO_CONTENT)
        }
        // Previously 204 regardless — and since the account list it searched
        // came from a swept key, always without deleting anything.
        false => Err(StatusCode::NOT_FOUND),
    }
}

// Confirm the directory entry before touching address-keyed rules. Disabled
// mailboxes may need repair before reactivation; aliases have no script.
async fn sieve_account(state: &WebState, address: String) -> Result<String, StatusCode> {
    let address = address.to_ascii_lowercase();
    state
        .core
        .login_principal(&address)
        .await
        .map_err(map_err)?;
    Ok(address)
}

pub async fn get_account_sieve(
    State(state): State<Arc<WebState>>,
    Extension(_operator): Extension<ManagementAdministrator>,
    Path(address): Path<String>,
) -> Result<Json<serde_json::Value>, StatusCode> {
    let address = sieve_account(&state, address).await?;
    let key = mailrs_core_sidestate::sieve_key(&address);
    let val = with_kevy(|c| c.get(key.as_bytes()).map_err(std::io::Error::from))?;
    let script = String::from_utf8(val.unwrap_or_default())
        .map_err(|_| StatusCode::INTERNAL_SERVER_ERROR)?;
    Ok(Json(serde_json::json!({ "script": script })))
}

#[derive(Debug, serde::Deserialize)]
pub struct SetSieveRequest {
    pub script: String,
}

pub async fn set_account_sieve(
    State(state): State<Arc<WebState>>,
    Extension(operator): Extension<ManagementAdministrator>,
    Path(address): Path<String>,
    Json(req): Json<SetSieveRequest>,
) -> Result<axum::response::Response, StatusCode> {
    use axum::response::IntoResponse;
    use mailrs_intake::sieve_policy::{Stored, store_script};
    let address = sieve_account(&state, address).await?;
    let domains = state
        .core
        .list_domains()
        .await
        .map_err(map_err)?
        .items
        .into_iter()
        .map(|d| d.name)
        .collect::<Vec<_>>();
    super::audit::record_required(&operator.id, "sieve.update.requested", &address, "")?;
    let stored = with_kevy(|db| {
        store_script(
            db,
            &address,
            &req.script,
            &domains,
            "management",
            chrono::Utc::now().timestamp(),
        )
    })?;
    match stored {
        Stored::Stored => {
            super::audit::record(&operator.id, "sieve.update", &address, "");
            Ok(StatusCode::NO_CONTENT.into_response())
        }
        Stored::Refused(reason) => Ok((
            StatusCode::UNPROCESSABLE_ENTITY,
            Json(serde_json::json!({ "message": reason })),
        )
            .into_response()),
    }
}

pub async fn delete_account_sieve(
    State(state): State<Arc<WebState>>,
    Extension(operator): Extension<ManagementAdministrator>,
    Path(address): Path<String>,
) -> Result<StatusCode, StatusCode> {
    let address = sieve_account(&state, address).await?;
    let key = mailrs_core_sidestate::sieve_key(&address);
    super::audit::record_required(&operator.id, "sieve.delete.requested", &address, "")?;
    with_kevy(|c| {
        c.del(&[key.as_bytes()])?;
        Ok(())
    })?;
    super::audit::record(&operator.id, "sieve.delete", &address, "");
    Ok(StatusCode::NO_CONTENT)
}

/// POST /api/admin/reconcile-maildir — count the mailboxes and message
/// files under `MAILRS_MAILDIR`. Read-only, and it does not compare them
/// with fastcore's index: indexing missed files is fastcore's self-heal.
pub async fn reconcile_maildir(
    Extension(operator): Extension<ManagementAdministrator>,
) -> Result<Json<serde_json::Value>, StatusCode> {
    let (_, users_scanned, messages_seen) = audited_maildir_counts(&operator).await?;
    Ok(Json(serde_json::json!({
        "users_scanned": users_scanned,
        "messages_seen": messages_seen,
    })))
}

pub(crate) async fn audited_maildir_counts(
    operator: &ManagementAdministrator,
) -> Result<(String, u64, u64), StatusCode> {
    super::audit::record_required(&operator.id, "maildir.count", "", "")?;
    let root = std::env::var("MAILRS_MAILDIR").unwrap_or_else(|_| "/data/maildir".into());
    let (users_scanned, messages_seen) = scan_maildir(root.clone())
        .await
        .map_err(|_| StatusCode::SERVICE_UNAVAILABLE)?;
    Ok((root, users_scanned, messages_seen))
}

/// `(mailboxes, message files)` under a maildir root laid out as
/// `<domain>/<local>/{cur,new}`. Dot-directories at the top are not
/// domains: `.deleted/` holds the mailboxes of deleted accounts, `.spool/`
/// the inbound queue. Shared by the REST route and the MCP tool.
pub(crate) async fn scan_maildir(root: String) -> std::io::Result<(u64, u64)> {
    tokio::task::spawn_blocking(move || count_maildir(std::path::Path::new(&root))).await?
}

fn count_maildir(root: &std::path::Path) -> std::io::Result<(u64, u64)> {
    let mut users = 0;
    let mut messages = 0;
    for domain in std::fs::read_dir(root)? {
        let domain = domain?;
        if !domain.file_type()?.is_dir() || domain.file_name().to_string_lossy().starts_with('.') {
            continue;
        }
        for user in std::fs::read_dir(domain.path())? {
            let user = user?;
            if !user.file_type()?.is_dir() {
                continue;
            }
            users += 1;
            for sub in ["cur", "new"] {
                let path = user.path().join(sub);
                match std::fs::symlink_metadata(&path) {
                    Ok(meta) if meta.is_dir() => (),
                    Ok(_) => continue,
                    Err(e) if e.kind() == std::io::ErrorKind::NotFound => continue,
                    Err(e) => return Err(e),
                }
                for file in std::fs::read_dir(path)? {
                    if file?.file_type()?.is_file() {
                        messages += 1;
                    }
                }
            }
        }
    }
    Ok((users, messages))
}

/// GET /api/admin/suppressions — every address outbound mail is held
/// back from, with what put it there (`hard_bounce` expires on its own,
/// `complaint` stays until removed here).
pub async fn list_suppressions(
    Extension(_operator): Extension<ManagementAdministrator>,
) -> Result<Json<serde_json::Value>, StatusCode> {
    use mailrs_core_sidestate::families::suppression;
    let entries = with_kevy(suppression::list)?;
    let items: Vec<serde_json::Value> = entries
        .into_iter()
        .map(|e| {
            serde_json::json!({
                "email": e.email,
                "source": e.source,
                "reason": e.reason,
                "added_at": e.added_at,
            })
        })
        .collect();
    Ok(Json(serde_json::json!({ "items": items })))
}

#[derive(serde::Deserialize)]
pub struct ClearSuppressions {
    address: Option<String>,
}

/// DELETE /api/admin/suppressions — `?address=` takes that one address
/// off the list; without it, every address.
pub async fn clear_suppressions(
    Extension(operator): Extension<ManagementAdministrator>,
    axum::extract::Query(q): axum::extract::Query<ClearSuppressions>,
) -> Result<StatusCode, StatusCode> {
    use mailrs_core_sidestate::families::suppression;
    match q.address {
        Some(address) => {
            let address = suppression::normalize(&address);
            if address.is_empty() {
                return Err(StatusCode::BAD_REQUEST);
            }
            super::audit::record_required(
                &operator.id,
                "suppressions.remove.requested",
                &address,
                "",
            )?;
            let a = address.clone();
            let removed = with_kevy(move |c| suppression::remove(c, &a))?;
            if !removed {
                return Err(StatusCode::NOT_FOUND);
            }
            super::audit::record(&operator.id, "suppressions.remove", &address, "");
        }
        None => {
            super::audit::record_required(&operator.id, "suppressions.clear.requested", "", "")?;
            let n = with_kevy(suppression::clear)?;
            super::audit::record(
                &operator.id,
                "suppressions.clear",
                "",
                &format!("removed={n}"),
            );
        }
    }
    Ok(StatusCode::NO_CONTENT)
}

/// POST /api/admin/cache/flush-conversations — no-op in the fastcore
/// architecture (kevy is the source of truth, no separate cache).
/// Returns 204 so admin panels showing this button don't hang.
pub async fn flush_conversations_cache(
    Extension(operator): Extension<ManagementAdministrator>,
) -> Result<StatusCode, StatusCode> {
    super::audit::record_required(
        &operator.id,
        "cache.flush_conversations",
        "",
        "no-op in fastcore",
    )?;
    Ok(StatusCode::NO_CONTENT)
}

/// GET /api/admin/rbl-status — the sender's latest daily check of our
/// sending addresses against the configured blocklists; empty until it
/// has run (it is off while no zones are configured).
pub async fn get_rbl_status() -> Result<Json<serde_json::Value>, StatusCode> {
    let val = with_kevy(|c| {
        c.get(mailrs_core_sidestate::families::egress::RBL_STATUS)
            .map_err(std::io::Error::from)
    })?;
    let parsed: serde_json::Value = val
        .map(|b| serde_json::from_slice(&b))
        .transpose()
        .map_err(|_| StatusCode::INTERNAL_SERVER_ERROR)?
        .unwrap_or_else(|| serde_json::json!({ "status": "unknown", "checked_at": null }));
    Ok(Json(parsed))
}

/// GET /api/admin/reputation — sender reputation snapshot from
/// `admin:reputation`. Empty until the reputation subsystem writes.
pub async fn get_reputation() -> Result<Json<serde_json::Value>, StatusCode> {
    let val = with_kevy(|c| c.get(b"admin:reputation").map_err(std::io::Error::from))?;
    let parsed: serde_json::Value = val
        .map(|b| serde_json::from_slice(&b))
        .transpose()
        .map_err(|_| StatusCode::INTERNAL_SERVER_ERROR)?
        .unwrap_or_else(|| serde_json::json!({ "score": null, "signals": [] }));
    Ok(Json(parsed))
}

/// GET /api/admin/spam-feedback-stats — aggregate spam-feedback hash
/// across all users. `spam_feedback:<user>` → { message_id -> label }.
/// Sum labels into { spam, ham, per_user }.
pub async fn get_spam_feedback_stats(
    State(state): State<Arc<WebState>>,
) -> Result<Json<serde_json::Value>, StatusCode> {
    let accounts = state.core.list_accounts().await.map_err(map_err)?.items;
    let mut spam_total = 0u64;
    let mut ham_total = 0u64;
    let mut per_user = serde_json::Map::new();
    for account in accounts {
        let addr_s = account.address;
        let key = format!("spam_feedback:{addr_s}");
        let flat = with_kevy(move |c| c.hgetall(key.as_bytes()).map_err(std::io::Error::from))?;
        let mut spam = 0u64;
        let mut ham = 0u64;
        let mut i = 0;
        while i + 1 < flat.len() {
            match std::str::from_utf8(&flat[i + 1]).unwrap_or("") {
                "spam" => spam += 1,
                "ham" => ham += 1,
                _ => {}
            }
            i += 2;
        }
        spam_total += spam;
        ham_total += ham;
        per_user.insert(addr_s, serde_json::json!({ "spam": spam, "ham": ham }));
    }
    Ok(Json(serde_json::json!({
        "spam": spam_total,
        "ham": ham_total,
        "per_user": per_user,
    })))
}

#[cfg(test)]
mod tests {
    use super::count_maildir;

    #[test]
    fn a_deleted_mailbox_is_not_counted_as_a_domain() {
        let root = tempfile::tempdir().unwrap();
        let mk = |rel: &str, files: usize| {
            let dir = root.path().join(rel);
            std::fs::create_dir_all(&dir).unwrap();
            for i in 0..files {
                std::fs::write(dir.join(format!("m{i}")), "x").unwrap();
            }
        };
        mk("example.test/alice/cur", 2);
        mk("example.test/alice/new", 1);
        mk("example.test/bob/cur", 0);
        mk(".deleted/example.test/carol.1760000000/cur", 5);
        mk(".spool/incoming/new", 3);
        std::fs::create_dir(root.path().join("example.test/alice/cur/subdir")).unwrap();
        assert_eq!(count_maildir(root.path()).unwrap(), (2, 3));
        assert!(count_maildir(&root.path().join("missing")).is_err());
    }
}
