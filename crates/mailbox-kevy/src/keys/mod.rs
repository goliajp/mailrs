//! KV key helpers — every key the kevy backend reads or writes.
//!
//! Single source of truth. Per-method implementations call these instead
//! of writing literal `format!` strings so renames stay local.

mod admin;
mod attachments;
mod missing_files;
mod threads;

pub use admin::*;
pub use attachments::*;
pub use missing_files::*;
pub use threads::*;

pub fn user_imap_file_uids(user: &str) -> String {
    format!("mailrs:user:{user}:imap:uid_by_file")
}

/// Per-user uid → message_id index — hash where field=uid, value=message_id.
/// Populated by the deliver path + `mailrs-fastcore-backfill-uid-index`.
pub fn user_msg_by_uid(user: &str) -> String {
    format!("mailrs:user:{user}:msg_by_uid")
}

/// Reverse index: `mailrs:user:<u>:uid_by_mid` — hash message_id → uid,
/// so a rerun of self-heal can reuse the previously-allocated uid
/// instead of burning a fresh one every tick. Preserves IMAP UIDVALIDITY
/// even when the fastcore process restarts.
pub fn user_uid_by_mid(user: &str) -> String {
    format!("mailrs:user:{user}:uid_by_mid")
}

/// Mailboxes this user has explicitly unsubscribed from.
pub fn imap_unsubscribed(user: &str) -> String {
    format!("mailrs:user:{user}:imap_unsubscribed")
}

/// Hash `mailrs:user:<u>:labels` — label id → the label as JSON.
pub fn user_labels(user: &str) -> String {
    format!("mailrs:user:{user}:labels")
}

/// String counter: `mailrs:user:<u>:label_next` — the last label id given.
pub fn user_label_next(user: &str) -> String {
    format!("mailrs:user:{user}:label_next")
}

/// Set `mailrs:user:<u>:label:<id>` — the conversations label `id` is on.
pub fn user_label_threads(user: &str, id: &str) -> String {
    format!("mailrs:user:{user}:label:{id}")
}

/// String counter: `mailrs:user:<u>:next_uid` — monotonic uid allocator.
/// `INCR` returns the next uid to assign; caller must persist the
/// mapping via [`user_uid_by_mid`] + [`user_msg_by_uid`] afterwards.
pub fn user_next_uid(user: &str) -> String {
    format!("mailrs:user:{user}:next_uid")
}

// v2.6.2 §P6 legacy drop: the legacy `mailrs:alias:<addr>` /
// `mailrs:domain:<name>` string keys and their companion
// `mailrs:{aliases,domains}:index` sets are gone. The v2 hash
// keyspace + range indexes below are canonical.

/// Per-thread message index — zset member = message_id (RFC string),
/// score = internal_date (epoch seconds). One ZRANGE returns the
/// full message timeline in order.
pub fn thread_messages(thread_id: &str) -> String {
    format!("mailrs:thread:{thread_id}:messages")
}

/// Per-user facts about one message — `blob_ref`, `uid`, `flags`, `modseq`.
///
/// The message equivalent of [`thread_user`], and for the same reason it
/// gives: a thread is multi-owner, so anything true of one owner and not
/// another belongs on a row of its own. Six such fields sat on the shared
/// `mailrs:msg:{mid}` blob until 2026-07-31, and on a multi-owner thread
/// each was whoever wrote last — measured, 74 messages served to a user the
/// row did not name. `blob_ref` was the only one that announced itself, by
/// naming a maildir file in somebody else's mailbox, so the body came back
/// empty. The other five were simply wrong.
pub fn user_message(user: &str, message_id: &str) -> String {
    format!("mailrs:usermsg:{user}:{message_id}")
}

/// The prefix a declared index over per-user message rows matches on.
///
/// **The trailing colon is load-bearing.** [`thread_user_messages`] spells
/// its keys `mailrs:usermsgs:` — one letter longer — and those are zsets,
/// not hashes. Without the colon this prefix would match them too and the
/// index would be fed keys that have no fields at all. See
/// `the_row_prefix_does_not_reach_the_zsets`.
pub const USER_MESSAGE_PREFIX: &[u8] = b"mailrs:usermsg:";

/// Aggregate index over per-user message rows: per-thread counts, grouped
/// by `crate::messages::group_key`'s composite column.
///
/// It replaces `count` / `unread_count` / `sent_count` maintained by hand on
/// two rows — and with them every repair path that exists because they
/// drift.
pub const IDX_USERMSG_COUNTS: &[u8] = b"mailrs_usermsg_counts";

/// The column [`IDX_USERMSG_COUNTS`] groups by.
pub const USER_MESSAGE_GROUP_FIELD: &[u8] = b"g";

/// Range index over per-user message rows by `tid`: every user's rows in
/// one thread, which is who still owns it. Read when deleting, so shared
/// records outlive one owner's delete.
pub const IDX_USERMSG_BY_TID: &[u8] = b"mailrs_usermsg_by_tid";

/// Every file name a user's copy of a message has had — SET of `blob_ref`
/// without the `:2,` flags. One Message-ID can sit in a mailbox several
/// times (Sent and INBOX, or INBOX once per alias it came through) while
/// the row names one file; a delete removes them all from this set.
///
/// A superset by design: a name that is gone unlinks as a no-op, so a move
/// only ever adds. `mailrs:usermsg-files:` does not start with
/// [`USER_MESSAGE_PREFIX`], so the row indexes never see these keys.
pub fn user_message_files(user: &str, message_id: &str) -> String {
    format!("mailrs:usermsg-files:{user}:{message_id}")
}

/// The messages one user has in one thread — zset, score = internal_date,
/// member = message_id (RFC string).
///
/// [`thread_messages`] is shared, so every owner of a thread is served every
/// message in it whoever it was delivered to. A mailbox contains the mail
/// its owner received; this is that set.
///
/// **Not** under `mailrs:threaduser:{user}:` — [`all_thread_ids_for_user`]
/// enumerates a user's threads with a `mailrs:threaduser:{user}:*` wildcard
/// and strips the prefix, so a key of the form
/// `mailrs:threaduser:{user}:{tid}:messages` is returned as a thread whose
/// id is `{tid}:messages`. That first spelling doubled the multi-owner
/// count from 74 to 148 the moment the backfill wrote its rows, which is
/// how it was caught.
///
/// [`all_thread_ids_for_user`]: crate::KevyMailboxStore::all_thread_ids_for_user
pub fn thread_user_messages(user: &str, thread_id: &str) -> String {
    format!("mailrs:usermsgs:{user}:{thread_id}")
}

/// Per-message JSON blob — value is a serialized MessageWire.
/// HGET on the `wire` field returns the message; HSET on it overwrites.
pub fn message_blob(message_id: &str) -> String {
    format!("mailrs:msg:{message_id}")
}

/// The four-layer fraud verdict for one message, as JSON.
///
/// Its own key rather than a field on the message blob or a column on
/// the row: it is written once at receive time, read only by the
/// review screen, and never sorted or filtered on. A column would put
/// it in every read of every message for the sake of the handful that
/// have one.
///
/// Keyed by message, not by user: the receiver formed one opinion
/// during one SMTP transaction. Which readers are *holding* the
/// conversation because of it is the per-user `quarantined` column's
/// question, and a different one.
pub fn fraud_verdict(message_id: &str) -> String {
    format!("mailrs:fraudverdict:{message_id}")
}

/// Why one recipient's copy of a message was filed where it was: their
/// sender rule, the classifier, their filter. Per recipient, unlike the
/// verdict beside it, because two recipients of one message file it by
/// their own rules. Written once on delivery.
pub fn message_placement(user: &str, message_id: &str) -> String {
    format!("mailrs:placement:{user}:{message_id}")
}

/// Mailbox hash. Fields: name, user, uidvalidity, uidnext, highest_modseq.
pub fn mailbox(mailbox_id: i64) -> String {
    format!("mailrs:mailbox:{mailbox_id}")
}

/// Per-user mailbox name index — zset(name → mailbox_id).
pub fn user_mailboxes(user: &str) -> String {
    format!("mailrs:user:{user}:mailboxes")
}

/// Message hash — every column from the `messages` table.
pub fn message(message_id: i64) -> String {
    format!("mailrs:message:{message_id}")
}

/// Per-mailbox uid index — zset(uid → message_id). Used by IMAP FETCH /
/// COPY / EXPUNGE.
pub fn mailbox_messages(mailbox_id: i64) -> String {
    format!("mailrs:mailbox:{mailbox_id}:messages")
}

/// `Message-ID` header → message_id mapping (per user, to keep tenancy).
pub fn message_by_message_id(user: &str, message_id_header: &str) -> String {
    format!("mailrs:message:by-message-id:{user}:{message_id_header}")
}

/// Maildir id → message_id mapping (per user + mailbox).
pub fn message_by_maildir(user: &str, mailbox_name: &str, maildir_id: &str) -> String {
    format!("mailrs:message:by-maildir:{user}:{mailbox_name}:{maildir_id}")
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The row prefix must not reach the per-user message **zsets**.
    ///
    /// `mailrs:usermsg:` and `mailrs:usermsgs:` differ by one letter, and
    /// only the trailing colon keeps a prefix match from crossing between
    /// them. The rows are hashes with a `g` field; the zsets have no fields
    /// at all, so an index that matched both would be fed keys it cannot
    /// read — and the failure would show up as a count, not an error.
    #[test]
    fn the_row_prefix_does_not_reach_the_zsets() {
        let row = user_message("u@x.com", "m1");
        let zset = thread_user_messages("u@x.com", "t1");
        let p = std::str::from_utf8(USER_MESSAGE_PREFIX).unwrap();

        assert!(row.starts_with(p), "{row} is what the index is for");
        assert!(!zset.starts_with(p), "{zset} must not be indexed as a row");
        // And state the near-miss outright, so dropping the colon fails here
        // rather than in a count nobody can explain.
        assert!(zset.starts_with("mailrs:usermsg"));
        let files = user_message_files("u@x.com", "m1");
        assert!(
            !files.starts_with(p),
            "{files} must not be indexed as a row"
        );
    }
}
