//! Agent keys and agent webhooks — the machine-to-machine surface.

use axum::{
    Json,
    extract::{Extension, Path},
    http::StatusCode,
};

use crate::handlers::complete::*;
use crate::handlers::conversations::AuthedUser;
use crate::handlers::kevy_util::with_kevy;

use mailrs_core_api::method::admin::AccountIdentity;

fn belongs_to(record: &serde_json::Value, owner: Option<AccountIdentity>) -> bool {
    record.is_object()
        && serde_json::from_value::<Option<AccountIdentity>>(record["identity"].clone())
            .is_ok_and(|stored| stored == owner)
}

pub async fn list_agent_keys(
    Extension(AuthedUser(user)): Extension<AuthedUser>,
    Extension(binding): Extension<crate::session::MailboxBinding>,
) -> Result<Json<serde_json::Value>, StatusCode> {
    let key = mailrs_core_sidestate::keys::credentials::agent_keys_key(&user);
    let vals = with_kevy(move |c| hgetall_values(c, &key))?;
    let items: Vec<serde_json::Value> = vals
        .into_iter()
        .filter_map(|v| serde_json::from_slice(&v).ok())
        .filter(|row| belongs_to(row, binding.0))
        .collect();
    Ok(Json(serde_json::json!({ "items": items })))
}

#[derive(Debug, serde::Deserialize)]
pub struct CreateAgentKeyRequest {
    #[serde(default)]
    pub name: String,
    #[serde(default)]
    pub scopes: Vec<String>,
    pub expires_at: Option<chrono::DateTime<chrono::Utc>>,
}

pub async fn create_agent_key(
    _: crate::session::confirm::Confirmed,
    axum::extract::State(state): axum::extract::State<std::sync::Arc<crate::WebState>>,
    crate::login_guard::ClientIp(source): crate::login_guard::ClientIp,
    headers: axum::http::HeaderMap,
    Extension(AuthedUser(user)): Extension<AuthedUser>,
    Extension(binding): Extension<crate::session::MailboxBinding>,
    Json(req): Json<CreateAgentKeyRequest>,
) -> Result<Json<serde_json::Value>, StatusCode> {
    crate::session::validate_agent_scopes(&req.scopes)?;
    if req.expires_at.is_some_and(|at| at <= chrono::Utc::now()) {
        return Err(StatusCode::BAD_REQUEST);
    }
    let (u, name, scopes) = (user.clone(), req.name.clone(), req.scopes.clone());
    let (id, secret) =
        with_kevy(move |c| mint_agent_key(c, &u, binding.0, &name, &scopes, req.expires_at))?;
    let detail = format!(
        "id={id} prefix={} name={} scopes={}",
        &secret[..8],
        req.name,
        req.scopes.join(",")
    );
    crate::handlers::audit::record(&user, "agent_key.create", &user, &detail);
    crate::handlers::owner_notice::notify_owner(
        Some(&state),
        &user,
        crate::security_mail::Notice::AgentKeyMade(req.name.clone()),
        crate::handlers::owner_notice::origin_of(&headers, &source.to_string()),
        &[],
    )
    .await;
    Ok(Json(serde_json::json!({ "id": id, "secret": secret })))
}

/// Write a new key for `user` and return its id and secret. The record in
/// `agent:keys:{user}` is what the key list shows and what revoking
/// removes. Authentication checks the index and the owner's record for
/// the same credential ID, including after restoring a backup.
pub(crate) fn mint_agent_key(
    c: &mut kevy_client::Connection,
    user: &str,
    identity: Option<mailrs_core_api::method::admin::AccountIdentity>,
    name: &str,
    scopes: &[String],
    expires_at: Option<chrono::DateTime<chrono::Utc>>,
) -> std::io::Result<(i64, String)> {
    let id = next_id(
        c,
        &mailrs_core_sidestate::keys::credentials::agent_keys_counter_key(user),
    )?;
    let owner_key = mailrs_core_sidestate::keys::credentials::agent_keys_key(user);
    let field = id.to_string();
    if id <= 0 || c.hget(owner_key.as_bytes(), field.as_bytes())?.is_some() {
        return Err(std::io::Error::other(
            "agent key counter conflicts with a stored credential",
        ));
    }
    let credential_id = uuid::Uuid::new_v4().to_string();
    let secret = format!("mk_{}", random_hex(24));
    let record = serde_json::json!({
        "id": id,
        "name": name,
        "credential_id": credential_id,
        "identity": identity,
        "scopes": scopes,
        "created_at": now_secs(),
        "expires_at": expires_at,
        "prefix": &secret[..8],
    });
    let index = serde_json::json!({ "user": user, "id": id, "identity": identity, "credential_id": credential_id });
    // A partial index cannot authenticate until its matching record is committed.
    c.set(
        crate::agent_key_index::index_key(&secret).as_bytes(),
        index.to_string().as_bytes(),
    )?;
    c.hset(
        owner_key.as_bytes(),
        &[(field.as_bytes(), record.to_string().as_bytes())],
    )?;
    Ok((id, secret))
}

pub async fn delete_agent_key(
    Extension(AuthedUser(user)): Extension<AuthedUser>,
    Extension(binding): Extension<crate::session::MailboxBinding>,
    Path(id): Path<i64>,
) -> Result<StatusCode, StatusCode> {
    let u = user.clone();
    let record = with_kevy(move |c| revoke_key_record(c, &u, id, Some(binding.0)))?;
    // the key list's prefix, so the row names which key it was
    if let Some(raw) = record {
        let prefix = serde_json::from_slice::<serde_json::Value>(&raw)
            .ok()
            .and_then(|v| v["prefix"].as_str().map(str::to_string))
            .unwrap_or_default();
        let detail = format!("id={id} prefix={prefix}");
        crate::handlers::audit::record(&user, "agent_key.revoke", &user, &detail);
    }
    Ok(StatusCode::NO_CONTENT)
}

/// Remove `user`'s key `id`; the record it had, or `None` when there was
/// none. Without its record the key resolves to nobody at once.
pub(crate) fn revoke_agent_key(
    c: &mut kevy_client::Connection,
    user: &str,
    id: i64,
) -> std::io::Result<Option<Vec<u8>>> {
    revoke_key_record(c, user, id, None)
}

fn revoke_key_record(
    c: &mut kevy_client::Connection,
    user: &str,
    id: i64,
    mailbox_owner: Option<Option<AccountIdentity>>,
) -> std::io::Result<Option<Vec<u8>>> {
    let key = mailrs_core_sidestate::keys::credentials::agent_keys_key(user);
    let field = id.to_string();
    let Some(record) = c.hget(key.as_bytes(), field.as_bytes())? else {
        return Ok(None);
    };
    let row = serde_json::from_slice::<serde_json::Value>(&record).ok();
    if mailbox_owner.is_some_and(|owner| !row.as_ref().is_some_and(|r| belongs_to(r, owner))) {
        return Ok(None);
    }
    // A directory restore can reuse the address and the numeric key ID.
    // Delete only the credential inspected above.
    if let kevy_client::Connection::Embedded(db) = c {
        let removed = db.atomic_all_shards(|tx| {
            if tx.hget(key.as_bytes(), field.as_bytes())?.as_deref() != Some(record.as_slice()) {
                return Ok(0);
            }
            tx.hdel(key.as_bytes(), &[field.as_bytes()])
        })?;
        if removed == 0 {
            return Ok(None);
        }
    } else {
        let script = b"if redis.call('HGET',KEYS[1],ARGV[1]) ~= ARGV[2] then return 0 end return redis.call('HDEL',KEYS[1],ARGV[1])";
        match c
            .pipeline(|p| {
                p.cmd(&[
                    b"EVAL",
                    script,
                    b"1",
                    key.as_bytes(),
                    field.as_bytes(),
                    &record,
                ]);
            })?
            .as_slice()
        {
            [kevy_client::Reply::Int(1)] => {}
            [kevy_client::Reply::Int(0)] => return Ok(None),
            _ => return Err(std::io::Error::other("credential revocation failed")),
        }
    }
    c.hdel(
        crate::agent_key_usage::hash_key(user).as_bytes(),
        &[field.as_bytes()],
    )?;
    // Also drop the secret index so revoked keys don't accumulate
    // forever. The record doesn't store the secret, so scan the
    // index for entries pointing at this owner and row.
    for idx_key in c.keys(crate::agent_key_index::PATTERN)? {
        let Some(raw) = c.get(&idx_key)? else {
            continue;
        };
        let matches = serde_json::from_slice::<serde_json::Value>(&raw)
            .map(|v| {
                v["user"].as_str() == Some(user)
                    && v["id"].as_i64() == Some(id)
                    && row.as_ref().is_some_and(|r| {
                        r["identity"] == v["identity"] && r["credential_id"] == v["credential_id"]
                    })
            })
            .unwrap_or(false);
        if matches {
            c.del(&[idx_key.as_slice()])?;
        }
    }
    Ok(Some(record))
}

/// The settings page's webhook surface, scoped to the signed-in user.
///
/// Same rows as the admin surface: a user's address *is* their account
/// address, so both now read and write `admin:webhooks:{address}` through
/// `core_sidestate::families::webhooks`. A separate `agent:webhooks:{user}`
/// namespace once made the two lists disjoint and their ids collide.
pub async fn list_agent_webhooks(
    Extension(AuthedUser(user)): Extension<AuthedUser>,
) -> Result<Json<mailrs_core_api::method::admin::WebhookListResponse>, StatusCode> {
    with_kevy(|db| mailrs_core_sidestate::families::webhooks::inventory(db, &user)).map(Json)
}

#[derive(Debug, serde::Deserialize)]
pub struct CreateAgentWebhookRequest {
    #[serde(default)]
    pub url: String,
    #[serde(default)]
    pub event_type: String,
    /// Only fire for mail from this address. Sent by the UI and stored by
    /// both the monolith (`crates/server/src/web/webhook.rs`) and the kevy
    /// family; this handler did not name it, so the value was dropped and
    /// the subscription was created unfiltered — a webhook the user scoped
    /// to one sender was stored as one that matches everything.
    #[serde(default)]
    pub filter_sender: Option<String>,
    /// Only fire for this conversation. Same history as `filter_sender`.
    #[serde(default)]
    pub filter_thread_id: Option<String>,
}

pub async fn create_agent_webhook(
    _: crate::session::confirm::Confirmed,
    Extension(AuthedUser(user)): Extension<AuthedUser>,
    Json(req): Json<CreateAgentWebhookRequest>,
) -> Result<impl axum::response::IntoResponse, StatusCode> {
    // a subscription to a name nothing raises would never fire
    if !mailrs_core_api::webhook_events::is_known(&req.event_type) {
        return Err(StatusCode::BAD_REQUEST);
    }
    let u = user.clone();
    let w = with_kevy(move |c| {
        mailrs_core_sidestate::families::webhooks::create(
            c,
            mailrs_core_sidestate::families::webhooks::NewWebhook {
                account_address: u,
                url: req.url,
                event_type: req.event_type,
                filter_sender: req.filter_sender,
                filter_thread_id: req.filter_thread_id,
            },
        )
    })?;
    // the id only: a webhook URL can carry the receiver's token
    crate::handlers::audit::record(&user, "webhook.create", &user, &format!("id={}", w.id));
    Ok(([(axum::http::header::CACHE_CONTROL, "no-store")], Json(w)))
}

pub async fn delete_agent_webhook(
    Extension(AuthedUser(user)): Extension<AuthedUser>,
    Path(id): Path<i64>,
) -> Result<StatusCode, StatusCode> {
    let u = user.clone();
    let removed =
        with_kevy(move |c| mailrs_core_sidestate::families::webhooks::delete_owned(c, id, &u))?;
    match removed {
        true => {
            crate::handlers::audit::record(&user, "webhook.delete", &user, &format!("id={id}"));
            Ok(StatusCode::NO_CONTENT)
        }
        false => Err(StatusCode::NOT_FOUND),
    }
}
