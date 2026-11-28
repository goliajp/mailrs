//! `/api/invites/{message_id}/rsvp` + `/api/invites/{message_id}/counter`
//! — iTIP RSVP and counter-proposal endpoints.
//!
//! Storage layout on network kevy:
//!
//! ```text
//! rsvp:<user>:<message_id>       hash { partstat, comment, recurrence_id, replied_at }
//! rsvp_counter:<user>:<message_id> hash { start, end, comment, sent_at }
//! ```
//!
//! **The reply is sent.** Until 2026-08-20 this wrote the choice to
//! kevy and stopped there — the paragraph here claimed it enqueued a
//! REPLY, and the word `outbound` appeared nowhere else in the file. So
//! pressing Accept told nobody: the organiser waited, the card said
//! "accepted" from local state, and nothing anywhere reported a
//! failure. The `rsvp:` row is still written, because it is what the
//! card reads back after a refresh; what is new is the message that
//! leaves.
//!
//! The iTIP body comes from `mailrs_ical::reply` — one attendee, the
//! request's UID and SEQUENCE echoed — because a reply that is subtly
//! wrong fails inside the organiser's client, where nobody here will
//! ever see it.

use axum::Json;
use axum::extract::{Extension, Path};
use axum::http::StatusCode;
use axum::response::IntoResponse;
use serde::{Deserialize, Serialize};

use std::sync::Arc;

use axum::extract::State;

use crate::WebState;
use crate::handlers::conversations::AuthedUser;
use crate::handlers::kevy_util::with_kevy;

fn now_secs() -> i64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_secs() as i64)
        .unwrap_or(0)
}

#[derive(Debug, Deserialize)]
pub struct RsvpRequest {
    pub partstat: String,
    #[serde(default)]
    pub comment: Option<String>,
    #[serde(default)]
    pub recurrence_id: Option<String>,
}

#[derive(Debug, Serialize)]
pub struct RsvpResponse {
    pub success: bool,
    /// Absent rather than null when there is nothing to say.
    ///
    /// `Option<String>` serialises to `null` by default, and the web's
    /// wire schema declares this `z.string().optional()` — which admits
    /// a missing key and refuses a null one. So every successful answer
    /// came back failing validation and the card said
    /// "Response failed validation (1 issue)" under buttons that had
    /// just worked. Two spellings of "nothing" on one wire is one too
    /// many; this sends the one the reader already agreed to.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub message: Option<String>,
}

/// POST /api/invites/{message_id}/rsvp — record the user's ACCEPT /
/// TENTATIVE / DECLINE response to a calendar invite.
pub async fn submit_rsvp(
    State(state): State<Arc<WebState>>,
    Extension(AuthedUser(user)): Extension<AuthedUser>,
    Path(message_id): Path<String>,
    Json(req): Json<RsvpRequest>,
) -> impl IntoResponse {
    let partstat = match req.partstat.to_uppercase().as_str() {
        s @ ("ACCEPTED" | "TENTATIVE" | "DECLINED") => s.to_string(),
        _ => {
            return (
                StatusCode::BAD_REQUEST,
                Json(RsvpResponse {
                    success: false,
                    message: Some("partstat must be ACCEPTED, TENTATIVE, or DECLINED".into()),
                }),
            );
        }
    };

    let refuse = |status, message: &str| {
        (
            status,
            Json(RsvpResponse {
                success: false,
                message: Some(message.to_owned()),
            }),
        )
    };
    let Ok(uid) = message_id.parse::<u32>() else {
        return refuse(StatusCode::BAD_REQUEST, "Invalid message UID");
    };
    let payload = match state.core.get_invite(&user, uid).await {
        Ok(payload) => payload,
        Err(mailrs_core_api::error::CoreApiError::NotFound(_)) => {
            return refuse(StatusCode::NOT_FOUND, "Invitation not found");
        }
        Err(error) => {
            tracing::warn!(%error, %uid, "could not load invitation");
            return refuse(StatusCode::BAD_GATEWAY, "Could not load the invitation");
        }
    };
    let Ok(invite) = mailrs_ical::ParsedInvite::deserialize(&payload) else {
        return refuse(
            StatusCode::INTERNAL_SERVER_ERROR,
            "Could not read the invitation",
        );
    };
    if !invite
        .attendees
        .iter()
        .any(|guest| guest.email.eq_ignore_ascii_case(&user))
    {
        return refuse(
            StatusCode::FORBIDDEN,
            "Only a listed attendee can respond to this invitation",
        );
    }
    let message_id = uid.to_string();
    let key = format!("rsvp:{user}:{message_id}");
    let answer = partstat.clone();
    let comment = req.comment.unwrap_or_default();
    let rec = req.recurrence_id.unwrap_or_default();
    let ts = now_secs().to_string();
    let write = with_kevy(move |c| {
        c.hset(
            key.as_bytes(),
            &[
                (b"partstat" as &[u8], partstat.as_bytes()),
                (b"comment", comment.as_bytes()),
                (b"recurrence_id", rec.as_bytes()),
                (b"replied_at", ts.as_bytes()),
            ],
        )?;
        Ok(())
    });
    if let Err(s) = write {
        return (
            s,
            Json(RsvpResponse {
                success: false,
                message: Some("storage error".into()),
            }),
        );
    }
    let event_uid = match file_answer(&state, &user, uid, &payload, &answer).await {
        Ok(uid) => Some(uid),
        Err(why) => {
            tracing::warn!(%user, %message_id, %why, "rsvp: the answer is not on the calendar");
            None
        }
    };
    announce_answer(&user, &message_id, event_uid.as_deref(), &answer);
    match send_reply(&invite, &user, uid, &answer) {
        Ok(()) => (
            StatusCode::OK,
            Json(RsvpResponse {
                success: true,
                message: None,
            }),
        ),
        // The choice is recorded either way — a reply that could not be
        // sent is not a reason to forget what the reader chose — but the
        // answer says so rather than reporting success for a message
        // that never left.
        Err(why) => (
            StatusCode::ACCEPTED,
            Json(RsvpResponse {
                success: false,
                message: Some(why),
            }),
        ),
    }
}

/// The `calendar.invite_answered` webhook event: the message answered, the
/// event when it is known, and the answer.
fn announce_answer(user: &str, message_uid: &str, event_uid: Option<&str>, partstat: &str) {
    use mailrs_core_sidestate::families::webhook_events::{self, Event, kinds};
    let mut data = serde_json::json!({ "message_uid": message_uid, "partstat": partstat });
    if let Some(uid) = event_uid {
        data["event_uid"] = uid.into();
    }
    let user = user.to_string();
    let written = with_kevy(move |c| {
        let event = Event {
            kind: kinds::CALENDAR_INVITE_ANSWERED,
            user: &user,
            sender: None,
            thread_id: None,
            data,
        };
        webhook_events::enqueue(c, &event, now_secs())
    });
    if let Err(s) = written {
        tracing::warn!(status = %s, "rsvp: webhook event not queued");
    }
}

/// Put the reader's answer on the event the invitation filed, filing the
/// event first when the invitation arrived before delivery did that; the
/// event's UID.
///
/// The answer is recorded and the reply goes out whether or not this
/// works; the caller logs why it did not.
async fn file_answer(
    state: &Arc<WebState>,
    user: &str,
    uid: u32,
    invite: &serde_json::Value,
    partstat: &str,
) -> Result<String, String> {
    use mailrs_core_sidestate::families::calendar_events as ev;

    let text = |field: &str| {
        invite
            .get(field)
            .and_then(|v| v.as_str())
            .unwrap_or_default()
    };
    let event_uid = text("uid").to_string();
    if event_uid.is_empty() {
        return Err("the invitation has no UID".into());
    }
    let method = text("method").to_uppercase();
    let sequence = invite.get("sequence").and_then(|v| v.as_i64()).unwrap_or(0) as i32;
    let mut row = ev::from_invite(&event_uid, &method, sequence, invite);
    // the mail the answer came from, so the calendar can open it
    row.message_id = state
        .core
        .get_message_by_uid_for_user(user, uid)
        .await
        .ok()
        .map(|m| m.message_id)
        .filter(|m| !m.is_empty());
    let user = user.to_string();
    let partstat = partstat.to_string();
    with_kevy(move |c| {
        if ev::get(c, &user, &row.uid)?.is_none() {
            ev::file_invite(c, &user, &row)?;
        }
        if let Some(mid) = &row.message_id {
            ev::set_message_id(c, &user, &row.uid, mid)?;
        }
        ev::set_partstat(c, &user, &row.uid, &partstat).map(|_| ())
    })
    .map_err(|s| format!("the calendar could not be written ({s})"))?;
    Ok(event_uid)
}

/// Build the iTIP REPLY and put it on the outbound queue.
///
/// Errors are strings for the caller to hand back: every one of them is
/// a thing the reader can act on ("this invitation names no organiser")
/// or a thing an operator must see, and swallowing them is how the
/// silence this replaces lasted a year.
fn send_reply(
    request: &mailrs_ical::ParsedInvite,
    user: &str,
    uid: u32,
    partstat: &str,
) -> Result<(), String> {
    use base64::Engine as _;

    let answer = mailrs_ical::reply::partstat_from_wire(partstat)
        .ok_or_else(|| format!("{partstat} is not an answer"))?;
    let organizer = mailrs_ical::reply::organizer_of(request)
        .map(|o| o.email.clone())
        .ok_or_else(|| "this invitation names no organizer to reply to".to_string())?;

    let now = chrono::Utc::now();
    let message_id = format!("<rsvp-{}-{uid}@{}>", now.timestamp(), domain_of(user));
    let email =
        mailrs_ical::reply::reply_message(request, user, answer, &now.to_rfc2822(), &message_id)
            .map_err(|e| format!("the reply could not be built: {e:?}"))?;

    let b64 = base64::engine::general_purpose::STANDARD.encode(&email);
    let sender = user.to_string();
    with_kevy(move |c| {
        mailrs_core_sidestate::families::outbound::write_fresh_pending(
            c,
            &mailrs_core_sidestate::families::outbound::FreshPending {
                sender: &sender,
                recipient: &organizer,
                message_data_base64: &b64,
                scheduled_at: None,
                original_sender: None,
                // Generated on the reader's behalf rather than composed,
                // so it does not belong in their Send list.
                send_id: None,
                account: None,
            },
            now.timestamp(),
        )
        .map(|_| ())
    })
    .map_err(|_| "the reply could not be queued".to_string())
}

fn domain_of(address: &str) -> &str {
    address
        .split_once('@')
        .map(|(_, d)| d)
        .unwrap_or("localhost")
}

#[derive(Debug, Deserialize)]
pub struct CounterRequest {
    pub start: String,
    pub end: String,
    #[serde(default)]
    pub comment: Option<String>,
}

/// POST /api/invites/{message_id}/counter — counter-propose a new time.
pub async fn submit_counter(
    Extension(AuthedUser(user)): Extension<AuthedUser>,
    Path(message_id): Path<String>,
    Json(req): Json<CounterRequest>,
) -> impl IntoResponse {
    let key = format!("rsvp_counter:{user}:{message_id}");
    let comment = req.comment.unwrap_or_default();
    let ts = now_secs().to_string();
    let start = req.start;
    let end = req.end;
    let write = with_kevy(move |c| {
        c.hset(
            key.as_bytes(),
            &[
                (b"start" as &[u8], start.as_bytes()),
                (b"end", end.as_bytes()),
                (b"comment", comment.as_bytes()),
                (b"sent_at", ts.as_bytes()),
            ],
        )?;
        Ok(())
    });
    match write {
        Ok(_) => (
            StatusCode::OK,
            Json(RsvpResponse {
                success: true,
                message: None,
            }),
        ),
        Err(s) => (
            s,
            Json(RsvpResponse {
                success: false,
                message: Some("storage error".into()),
            }),
        ),
    }
}
