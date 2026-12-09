//! The list parameters of `GET /api/conversations`, and the core filter
//! they name.

use mailrs_core_api::types::ConversationFilter;
use serde::Deserialize;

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
mod tests {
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
