//! Fastcore-native handlers for every remaining route the React UI can
//! hit. Missing routes were making the dashboard / admin / password
//! reset flows either 404 or 500. Fill them all in — real
//! implementations where possible, safe empty defaults where the
//! feature isn't wired up yet.

use std::sync::Arc;

use crate::handlers::kevy_util::with_kevy;
use axum::{
    Json,
    extract::{Extension, Path, Query, State},
    http::StatusCode,
};

use crate::WebState;
use crate::handlers::conversations::AuthedUser;

// Split by subject on 2026-08-02 — 1,687 lines holding password recovery,
// TOTP, system config, groups, audit and the agent surface. Re-exported so
// every `handlers::complete::…` path in the router keeps resolving.
pub(crate) use crate::handlers::apps_keys::*;
pub(crate) use crate::handlers::audit_read::*;
pub(crate) use crate::handlers::auth_recovery::*;
pub(crate) use crate::handlers::groups::*;
pub(crate) use crate::handlers::system_config::*;

pub(crate) mod greylist;
mod queue;
pub use greylist::*;
pub use queue::*;

pub(crate) fn hgetall_values(
    c: &mut kevy_client::Connection,
    key: &str,
) -> std::io::Result<Vec<Vec<u8>>> {
    let flat = c.hgetall(key.as_bytes())?;
    Ok(flat
        .into_iter()
        .enumerate()
        .filter_map(|(i, v)| if i % 2 == 1 { Some(v) } else { None })
        .collect())
}

pub(crate) fn now_secs() -> i64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_secs() as i64)
        .unwrap_or(0)
}

pub(crate) fn next_id(c: &mut kevy_client::Connection, counter_key: &str) -> std::io::Result<i64> {
    // v2 Stage B.2: single-op INCR — kevy-side atomic, no read-modify-
    // write race. Prior get + parse + set could let two concurrent
    // /api/prefs writes both read the same current value and both
    // set the same next id, losing one row.
    c.incr(counter_key.as_bytes()).map_err(std::io::Error::from)
}

pub(crate) fn random_hex(bytes: usize) -> String {
    let mut b = vec![0u8; bytes];
    rand_core::Rng::fill_bytes(&mut rand_core::UnwrapErr(getrandom::SysRng), &mut b);
    b.iter().map(|x| format!("{x:02x}")).collect()
}

pub(crate) fn map_core_err(e: mailrs_core_api::error::CoreApiError) -> StatusCode {
    StatusCode::from_u16(e.status_code()).unwrap_or(StatusCode::INTERNAL_SERVER_ERROR)
}

// ── /api/mail/stats — dashboard summary ────────────────────────────

/// GET /api/mail/stats — combined dashboard counters from fastcore.
/// Combines mailbox counters with the signed-in account’s shared storage usage:
/// `{ categories, storage_bytes, total_messages, unread_messages }`.
pub async fn get_mail_stats(
    State(state): State<Arc<WebState>>,
    Extension(AuthedUser(user)): Extension<AuthedUser>,
) -> Result<Json<serde_json::Value>, StatusCode> {
    let cats = state
        .core
        .conversation_categories(&user)
        .await
        .map_err(map_core_err)?;
    let unseen = state.core.unseen_count(&user).await.map_err(map_core_err)?;
    let mailboxes = state
        .core
        .mailbox_totals(&user)
        .await
        .map_err(map_core_err)?;
    // An older core has only the Inbox estimate during a rolling upgrade.
    let total = mailboxes.stored_messages.unwrap_or_else(|| {
        mailboxes
            .items
            .iter()
            .find(|m| m.name.eq_ignore_ascii_case("INBOX"))
            .map_or(0, |m| u64::from(m.uidnext.saturating_sub(1)))
    });
    let storage_bytes =
        with_kevy(|conn| mailrs_core_sidestate::families::quota_limits::used(conn, &user))?;
    Ok(Json(serde_json::json!({
        "categories": cats.categories,
        "storage_bytes": storage_bytes,
        "total_messages": total,
        "unread_messages": unseen.count,
    })))
}

// ── Auth extras (OIDC / password reset / recovery / TOTP) ─────────

// ── /api/mail/keys/status — PGP setup status ──────────────────────

// ── /api/mail/messages/{uid} — single message (metadata + body) ───

pub async fn get_message_single(
    State(state): State<Arc<WebState>>,
    Extension(AuthedUser(user)): Extension<AuthedUser>,
    Path(uid): Path<u32>,
) -> Result<Json<serde_json::Value>, StatusCode> {
    let w = state
        .core
        .get_message_by_uid_for_user(&user, uid)
        .await
        .map_err(map_core_err)?;
    let maildir_root = std::env::var("MAILRS_MAILDIR").unwrap_or_else(|_| "/data/maildir".into());
    let mut text_body: Option<String> = None;
    let mut html_body: Option<String> = None;
    if let Some((path, id)) =
        crate::handlers::messages::blob_ref_location(&maildir_root, &user, &w.blob_ref)
    {
        use mailrs_message_store::MessageStore;
        let store = mailrs_message_store::MaildirStore;
        if let Ok(Some(bytes)) = store.fetch(&path, &id).await {
            let root = mailrs_mime::parse(&bytes);
            for part in root.walk() {
                let mt = part.content_type.mime_type();
                if text_body.is_none() && mt == "text/plain" {
                    text_body = part.body_text();
                } else if html_body.is_none() && mt == "text/html" {
                    html_body = part.body_text();
                }
                if text_body.is_some() && html_body.is_some() {
                    break;
                }
            }
        }
    }
    // NOTE: legacy `id` field dropped 2026-07-08 (was always 0 under
    // fastcore's kevy-only architecture). Callers must use `uid` as
    // the per-user unique identity. See ThreadMessageResponse for the
    // matching rationale.
    // The invitation, when the row says there is one. Asked of the
    // core rather than read here: the event lives in fastcore's
    // embedded kevy and this process talks to the *network* one — the
    // distinction that made `mark_not_junk` write into a store nobody
    // read.
    //
    // The payload was written at delivery; what depends on today — the
    // next occurrence of a recurring meeting — is added now, once for
    // every client, so none of them expands a rule of its own.
    let invite_payload = if w.invite_method.is_empty() {
        None
    } else {
        state.core.get_invite(&user, w.uid).await.ok().map(|mut p| {
            mailrs_core_sidestate::families::calendar_events::series::annotate(
                &mut p,
                chrono::Utc::now(),
            );
            p
        })
    };
    // The answer this reader already gave, if any. Written by
    // `handlers::invites` into the *network* store under
    // `rsvp:{user}:{uid}` — keyed by uid because that is what the route
    // takes and what the client sends.
    // Older servers saved a local answer before checking the guest list.
    // Suppress it when the stored invitation identifies a different audience.
    let forwarded_request = w.invite_method.eq_ignore_ascii_case("REQUEST")
        && invite_payload
            .as_ref()
            .and_then(|invite| invite.get("attendees"))
            .and_then(|attendees| attendees.as_array())
            .is_some_and(|attendees| {
                !attendees.iter().any(|guest| {
                    guest
                        .get("email")
                        .and_then(|email| email.as_str())
                        .is_some_and(|address| address.eq_ignore_ascii_case(&user))
                })
            });
    let (rsvp_status, rsvp_at) = if w.invite_method.is_empty() || forwarded_request {
        (None, None)
    } else {
        let key = format!("rsvp:{user}:{}", w.uid);
        with_kevy(move |c| {
            let partstat = c
                .hget(key.as_bytes(), b"partstat")?
                .map(|v| String::from_utf8_lossy(&v).into_owned());
            let at = c
                .hget(key.as_bytes(), b"replied_at")?
                .map(|v| String::from_utf8_lossy(&v).into_owned());
            Ok((partstat, at))
        })
        .unwrap_or((None, None))
    };
    Ok(Json(serde_json::json!({
        "uid": w.uid,
        "sender": mailrs_rfc2047::decode(w.sender.as_bytes()).into_owned(),
        "recipients": mailrs_rfc2047::decode(w.recipients.as_bytes()).into_owned(),
        "subject": w.subject,
        "internal_date": w.internal_date,
        "message_id": w.message_id,
        "text_body": text_body,
        "html_body": html_body,
        "flags": w.flags,
        // Empty string, not null, for the overwhelming majority that
        // carry no calendar part: the field is a method name or it is
        // absent, and the client tests it for truthiness either way.
        "invite_method": w.invite_method,
        "invite_payload": invite_payload,
        "rsvp_status": rsvp_status,
        "rsvp_at": rsvp_at,
    })))
}

// ── Calendar (CalDAV placeholder) ──────────────────────────────────

pub async fn calendar_feeds() -> Json<serde_json::Value> {
    Json(serde_json::json!({ "items": [] }))
}

#[derive(Debug, serde::Deserialize)]
pub struct CalendarConflictsQuery {
    #[serde(default)]
    pub start: Option<String>,
    #[serde(default)]
    pub end: Option<String>,
}

pub async fn calendar_conflicts(
    Query(_q): Query<CalendarConflictsQuery>,
) -> Json<serde_json::Value> {
    Json(serde_json::json!({ "conflicts": [] }))
}

// ── Admin: audit-log messages/raw + audit/accounts + audit/conversations ────

// ── Admin: system-config ─────────────────────────────

// ── Agent: keys + webhooks (per-user) ─────────────────────────────
