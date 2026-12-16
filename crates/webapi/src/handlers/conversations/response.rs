//! The row shape the web client draws for a conversation.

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

#[cfg(test)]
mod tests {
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
