//! `/api/conversations*` REST handlers — thin shims that delegate to the
//! core RPC client.

use std::sync::Arc;

use axum::{
    Json,
    extract::{Extension, Path, Query, State},
    http::StatusCode,
};
use mailrs_core_api::method::conversation as wire;
use mailrs_core_api::types::ConversationFilter;
use serde::Deserialize;

use crate::WebState;

// Split by subject on 2026-08-02. Re-exported so the router keeps
// naming `handlers::conversations::…`.
pub use crate::handlers::conversation_body::*;
pub use crate::handlers::conversation_verbs::*;

/// Resolved user identity carried via axum Extension by the auth layer
/// (set by `session::session_auth_middleware`).
#[derive(Debug, Clone)]
pub struct AuthedUser(pub String);

/// Optional display name from the session blob — set by the auth layer
/// when available, blank when the dev fallback header path is used.
#[derive(Debug, Clone, Default)]
pub struct AuthedDisplayName(pub String);

/// GET /api/conversations  — query-string filter, returns the list.
#[derive(Debug, Deserialize, Default)]
pub struct ListQuery {
    #[serde(default = "default_limit")]
    pub limit: u32,
    #[serde(default, alias = "before")]
    pub before_ts: Option<i64>,
    pub category: Option<String>,
    pub folder: Option<String>,
    #[serde(default)]
    pub archived: bool,
    /// Show conversations held as suspected fraud in place, marked.
    ///
    /// Off by default, which is what the reader's own setting means
    /// when they have not changed it. A query parameter rather than a
    /// server-side policy: what is held was decided at receive time,
    /// and whether this reader wants to look at it is a different
    /// question asked on every request.
    #[serde(default)]
    pub include_quarantined: bool,
    /// The Trash instead of the lists; `archived` and `folder` are then
    /// ignored, since the Trash holds conversations from all of them.
    #[serde(default)]
    pub trashed: bool,
    /// One label's conversations; `folder` and `archived` are then ignored.
    pub label: Option<String>,
    pub unread: Option<bool>,
    pub starred: Option<bool>,
    /// The Pinned list.
    pub pinned: Option<bool>,
    /// The Snoozed list: conversations put away until a time still to come.
    pub snoozed: Option<bool>,
    /// One section of the sectioned inbox: `reply`, `awaiting`, `new`,
    /// `feed` or `other`.
    pub section: Option<String>,
    /// With `section=awaiting`: only conversations waiting since this epoch
    /// second or earlier. The client works it out from the reader's
    /// follow-up setting.
    pub followup_due_by: Option<i64>,
    /// Only the reader's team conversations assigned to the reader.
    #[serde(default)]
    pub assigned_to_me: bool,
    /// Comma-separated account ids to narrow the list to.
    ///
    /// A query string, so the empty string is a real value and means
    /// "this deployment's own mail" — which is why the parameter is
    /// absent rather than empty when nothing is being narrowed. Sent
    /// as `accounts=` + ids so a link can carry it.
    pub accounts: Option<String>,
    /// The `cursor` of the last row of the previous page: the rows after
    /// it. Not together with `before_ts`.
    pub cursor: Option<String>,
}

fn default_limit() -> u32 {
    50
}

impl ListQuery {
    /// Whether these parameters name a list rather than leave it open.
    ///
    /// `category`, `include_quarantined`, `accounts` and `followup_due_by`
    /// refine a list and do not name one; `limit`, `before_ts` and
    /// `cursor` page it. Every list a client draws names itself by one of
    /// the others, so a request with none of them is a request about the
    /// whole mailbox, which is how `mark-all-read` has read it since
    /// before it could scope.
    pub fn names_a_list(&self) -> bool {
        self.folder.is_some()
            || self.archived
            || self.trashed
            || self.label.is_some()
            || self.unread.is_some()
            || self.starred.is_some()
            || self.pinned.is_some()
            || self.snoozed.is_some()
            || self.section.is_some()
            || self.assigned_to_me
    }

    /// The list these parameters name, as the core is asked for it.
    ///
    /// One reading for the list and for the search inside it, so the two
    /// cannot scope to different conversations.
    pub fn filter(self) -> ConversationFilter {
        ConversationFilter {
            label: self.label,
            accounts: parse_accounts(self.accounts.as_deref()),
            limit: self.limit,
            before_ts: self.before_ts,
            after_cursor: self.cursor,
            category: self.category,
            domains: None,
            archived: self.archived,
            trashed: self.trashed,
            include_quarantined: self.include_quarantined,
            folder: self.folder,
            unread: self.unread,
            starred: self.starred,
            pinned: self.pinned,
            snoozed: self.snoozed,
            section: self.section,
            followup_due_by: self.followup_due_by,
            assigned_to_me: self.assigned_to_me,
        }
    }
}

/// The `accounts=` parameter, as the core reads it.
///
/// Absent is every account. Present and empty is a filter nothing
/// satisfies, and that distinction is the whole point: somebody who
/// unchecked every box gets an empty list, not the unfiltered one.
/// A single empty id — `accounts=,` would be two — is this
/// deployment's own mail, which is an account like the rest.
///
/// **No client produces the empty form**: all three refuse to untick
/// the last box, because a list narrowed to no accounts is a blank
/// screen whose only way back is the control that produced it. The
/// branch stays because a link can carry it, and because dropping it
/// would make `accounts=` mean "every account" — which is the one
/// reading that loses the distinction.
fn parse_accounts(raw: Option<&str>) -> Option<Vec<String>> {
    let raw = raw?;
    if raw.is_empty() {
        return Some(Vec::new());
    }
    Some(raw.split(',').map(|s| s.trim().to_string()).collect())
}

#[cfg(test)]
mod participant_tests {
    use super::ConversationResponse;

    /// prod listed `"Example, Inc." <invoice+statements@mail.example.com>`
    /// as `"example +1`, with a `"` for an avatar.
    #[test]
    fn a_quoted_display_name_with_a_comma_is_one_participant() {
        let wire: mailrs_core_api::types::ConversationSummaryWire =
            serde_json::from_value(serde_json::json!({
                "thread_id": "t1",
                "subject": "Your receipt",
                "participants": "\"Example, Inc.\" <invoice@mail.example.com>,me@golia.jp",
                "message_count": 1,
                "unread_count": 0,
                "last_date": 0,
                "category": "",
                "flagged": false,
                "snippet": "",
                "pinned": false,
                "archived": false,
                "importance_level": "",
                "importance_score": 0.0,
                "requires_action": false,
                "sent_count": 0
            }))
            .unwrap();
        let resp = ConversationResponse::from(wire);
        assert_eq!(
            resp.participants,
            [
                "\"Example, Inc.\" <invoice@mail.example.com>",
                "me@golia.jp"
            ]
        );
    }
}

#[cfg(test)]
mod account_param_tests {
    use super::parse_accounts;

    #[test]
    fn absent_is_every_account() {
        assert_eq!(parse_accounts(None), None);
    }

    /// Unchecking every box is a question with an empty answer, not a
    /// question that was never asked.
    #[test]
    fn empty_is_a_filter_nothing_satisfies() {
        assert_eq!(parse_accounts(Some("")), Some(Vec::new()));
    }

    #[test]
    fn ids_are_split_and_trimmed() {
        assert_eq!(
            parse_accounts(Some("ext_a, ext_b")),
            Some(vec!["ext_a".to_string(), "ext_b".to_string()])
        );
    }

    /// The empty id is this server's own mail, so a list containing it
    /// is not the same as an empty list.
    #[test]
    fn our_own_mail_can_be_named() {
        assert_eq!(
            parse_accounts(Some(",ext_a")),
            Some(vec![String::new(), "ext_a".to_string()])
        );
    }
}

/// Wire shape the React UI expects for /api/conversations.
///
/// Same as monolith's `ConversationResponse` — critical difference from
/// fastcore's `ConversationSummaryWire` is `participants` is a `Vec<String>`
/// (split by comma) instead of the raw csv string. UI does
/// `convo.participants[0]` which on a plain string returns the first
/// CHARACTER, not the first sender.
#[derive(serde::Serialize)]
pub struct ConversationResponse {
    pub thread_id: String,
    pub subject: String,
    pub participants: Vec<String>,
    pub message_count: u32,
    pub unread_count: u32,
    pub last_date: i64,
    pub category: String,
    pub flagged: bool,
    pub snippet: String,
    pub pinned: bool,
    pub archived: bool,
    /// Held as suspected fraud. The client marks the row rather than
    /// drawing an ordinary one — a held conversation shown without a
    /// mark is worse than one hidden.
    pub quarantined: bool,
    pub importance_level: String,
    pub importance_score: f32,
    pub requires_action: bool,
    pub received_count: u32,
    pub sent_count: u32,
    /// Which connected mailbox this arrived at, empty for our own.
    pub account_id: String,
    /// Epoch seconds this reader moved it to the Trash, or 0.
    pub trashed_at: i64,
    /// Ids of this reader's labels on it.
    pub labels: Vec<String>,
    /// The sectioned inbox's section, empty when not decided yet.
    pub section: String,
    /// Epoch seconds the reader started waiting on a person's reply, or 0.
    pub awaiting_since: i64,
    /// The team conversation this is the reader's copy of,
    /// `"{group}:{conversation}"`; empty when it is not a team copy.
    pub shared_conv: String,
    /// The team member who answers it; empty for nobody.
    pub assignee: String,
    /// Hand back as `cursor` for the rows after this one. Opaque.
    #[serde(skip_serializing_if = "String::is_empty")]
    pub cursor: String,
}

impl From<mailrs_core_api::types::ConversationSummaryWire> for ConversationResponse {
    fn from(w: mailrs_core_api::types::ConversationSummaryWire) -> Self {
        let participants: Vec<String> = mailrs_rfc5322::split_list(&w.participants)
            .map(|s| mailrs_rfc2047::decode(s.as_bytes()).into_owned())
            .filter(|s| !s.is_empty())
            .collect();
        let received_count = w.message_count.saturating_sub(w.sent_count);
        Self {
            account_id: w.account_id,
            thread_id: w.thread_id,
            subject: w.subject,
            participants,
            message_count: w.message_count,
            unread_count: w.unread_count,
            last_date: w.last_date,
            category: w.category,
            flagged: w.flagged,
            snippet: w.snippet,
            pinned: w.pinned,
            archived: w.archived,
            quarantined: w.quarantined,
            importance_level: w.importance_level,
            importance_score: w.importance_score,
            requires_action: w.requires_action,
            // idempotent rfc2047 pass: rows ingested before the from/to
            // decode fix (fastcore lib.rs) still hold =?..?= runes
            received_count,
            sent_count: w.sent_count,
            trashed_at: w.trashed_at,
            labels: w.labels,
            section: w.section,
            awaiting_since: w.awaiting_since,
            shared_conv: w.shared_conv,
            assignee: w.assignee,
            cursor: w.cursor,
        }
    }
}

pub(crate) async fn get_conversations(
    State(state): State<Arc<WebState>>,
    Extension(AuthedUser(user)): Extension<AuthedUser>,
    service: Option<Extension<crate::session::service::ServiceCaller>>,
    Query(q): Query<ListQuery>,
) -> Result<Json<Vec<ConversationResponse>>, StatusCode> {
    if q.before_ts.is_some() && q.cursor.is_some() {
        return Err(StatusCode::BAD_REQUEST);
    }
    let req = wire::ListConversationsRequest { filter: q.filter() };
    let resp = state
        .core
        .list_conversations(&user, &req)
        .await
        .map_err(map_err)?;
    let mut rows: Vec<ConversationResponse> = resp.items.into_iter().map(Into::into).collect();
    if service.is_some_and(|Extension(caller)| !caller.read_content) {
        for row in &mut rows {
            row.snippet.clear();
        }
    }
    Ok(Json(rows))
}

/// GET /api/conversations/categories — return bare `Vec<CategoryCount>`
/// (monolith shape, not wrapped in `{"categories": [...]}`).
pub async fn get_categories(
    State(state): State<Arc<WebState>>,
    Extension(AuthedUser(user)): Extension<AuthedUser>,
) -> Result<Json<Vec<wire::CategoryCount>>, StatusCode> {
    state
        .core
        .conversation_categories(&user)
        .await
        .map(|r| Json(r.categories))
        .map_err(map_err)
}

/// GET /api/mail/sent — one row per outbound message (not per thread),
/// newest first, each carrying the recipient (To) + thread_id + uid so
/// the Sent view lists every sent message and a click focuses it.
pub async fn list_sent_messages(
    State(state): State<Arc<WebState>>,
    Extension(AuthedUser(user)): Extension<AuthedUser>,
) -> Result<Json<Vec<mailrs_core_api::method::thread::SentMessageSummary>>, StatusCode> {
    let resp = state
        .core
        .list_sent_messages(&user)
        .await
        .map_err(map_err)?;
    Ok(Json(resp.items))
}

/// GET /api/conversations/{thread_id} — return `Vec<ThreadMessageResponse>`
/// with monolith's exact wire shape (attachments, text_body, ...) so the
/// React UI can safely reach into arrays without null-guards.
pub async fn get_thread_messages(
    State(state): State<Arc<WebState>>,
    Extension(AuthedUser(user)): Extension<AuthedUser>,
    Path(thread_id): Path<String>,
) -> Result<Json<Vec<ThreadMessageResponse>>, StatusCode> {
    Ok(Json(thread_messages_for(&state, &user, &thread_id).await?))
}

/// The thread's messages, enriched from maildir.
///
/// Split out of the handler so a second caller can read the same rows
/// the client sees. `POST /api/mail/unsubscribe` needs the message's
/// own `List-Unsubscribe` header, and taking it from here rather than
/// from the request body is what stops the endpoint being a request
/// forwarder pointed at any URL a caller names.
pub(crate) async fn thread_messages_for(
    state: &Arc<WebState>,
    user: &str,
    thread_id: &str,
) -> Result<Vec<ThreadMessageResponse>, StatusCode> {
    let resp = state
        .core
        .list_thread_messages(user, thread_id)
        .await
        .map_err(map_err)?;
    let maildir_root = std::env::var("MAILRS_MAILDIR").unwrap_or_else(|_| "/data/maildir".into());
    let store = mailrs_message_store::MaildirStore;
    let mut items = Vec::with_capacity(resp.items.len());
    for w in resp.items {
        items.push(enrich_with_body(&store, &maildir_root, user, w).await);
    }
    Ok(items)
}

/// GET /api/conversations/unseen-count — `{"count", "inbox", "np"}`: the
/// unread conversations outside Junk, and how many of them each of the
/// Inbox and Notifications & Promotions lists.
pub async fn get_unseen_count(
    State(state): State<Arc<WebState>>,
    Extension(AuthedUser(user)): Extension<AuthedUser>,
) -> Result<Json<serde_json::Value>, StatusCode> {
    state
        .core
        .unseen_count(&user)
        .await
        .map(|r| Json(serde_json::json!({ "count": r.count, "inbox": r.inbox, "np": r.np })))
        .map_err(map_err)
}

pub(crate) fn map_err(e: mailrs_core_api::error::CoreApiError) -> StatusCode {
    let code = e.status_code();
    StatusCode::from_u16(code).unwrap_or(StatusCode::INTERNAL_SERVER_ERROR)
}

#[cfg(test)]
mod cc_tests {
    use super::extract_cc_header;

    #[test]
    fn returns_none_when_no_cc_header() {
        let m = b"From: a@x\r\nTo: b@x\r\nSubject: hi\r\n\r\nbody";
        assert_eq!(extract_cc_header(m), None);
    }

    #[test]
    fn extracts_single_line_cc() {
        let m = b"From: a@x\r\nTo: b@x\r\nCc: c@x, d@x\r\nSubject: hi\r\n\r\nbody";
        assert_eq!(extract_cc_header(m).as_deref(), Some("c@x, d@x"));
    }

    #[test]
    fn extracts_folded_cc() {
        let m = b"From: a@x\r\nCc: c@x,\r\n d@x,\r\n\te@x\r\nSubject: hi\r\n\r\nbody";
        assert_eq!(extract_cc_header(m).as_deref(), Some("c@x, d@x, e@x"));
    }

    #[test]
    fn case_insensitive_header_name() {
        let m = b"From: a@x\r\nCC: c@x\r\n\r\nbody";
        assert_eq!(extract_cc_header(m).as_deref(), Some("c@x"));
    }

    #[test]
    fn stops_at_header_terminator() {
        let m = b"From: a@x\r\n\r\nCc: fake@x\r\nbody";
        assert_eq!(extract_cc_header(m), None);
    }

    #[test]
    fn empty_cc_returns_none() {
        let m = b"From: a@x\r\nCc:   \r\n\r\nbody";
        assert_eq!(extract_cc_header(m), None);
    }
}

#[cfg(test)]
mod unsubscribe_header_tests {
    use super::super::conversation_body::extract_header;

    /// The two headers differ by a suffix, and the prefix match has to
    /// include the colon or every message would report its `-Post`
    /// value as the target list.
    #[test]
    fn list_unsubscribe_does_not_match_list_unsubscribe_post() {
        let m = b"From: a@x\r\nList-Unsubscribe-Post: List-Unsubscribe=One-Click\r\n\
                  List-Unsubscribe: <https://e.example/u>\r\n\r\nbody";
        assert_eq!(
            extract_header(m, b"list-unsubscribe:").as_deref(),
            Some("<https://e.example/u>")
        );
        assert_eq!(
            extract_header(m, b"list-unsubscribe-post:").as_deref(),
            Some("List-Unsubscribe=One-Click")
        );
    }

    /// Unfolding leaves the fold's space behind, which is what
    /// `mailrs_clean::parse_unsubscribe` then takes back out of a web
    /// target. The two halves have to agree or long links stay broken.
    #[test]
    fn a_folded_unsubscribe_header_arrives_as_one_value_with_the_fold_space() {
        let m = b"From: a@x\r\nList-Unsubscribe: <https://e.example/optin/4bda\r\n f716929>\r\n\r\nbody";
        let raw = extract_header(m, b"list-unsubscribe:").expect("header");
        assert_eq!(raw, "<https://e.example/optin/4bda f716929>");
        let parsed = mailrs_clean::parse_unsubscribe(&raw, None).expect("target");
        assert_eq!(parsed.http, vec!["https://e.example/optin/4bdaf716929"]);
    }
}
