// README examples assume the default (PostgreSQL) backend — its
// doctests construct a `sqlx::PgPool`, which doesn't typecheck when
// the `spg` feature swaps `BackendPool` to `SpgPool`. Skip the README
// doctests on that axis; the crate docs themselves stay identical.
#![cfg_attr(all(feature = "pg", not(feature = "spg")), doc = include_str!("../README.md"))]
#![cfg_attr(
    feature = "spg",
    doc = "Mailbox metadata storage over the spg-embedded backend (see README.md)."
)]
#![cfg_attr(
    not(feature = "pg"),
    doc = "Mailbox metadata storage: the `MailboxStore` trait, its types and the threading helpers (see README.md)."
)]
#![deny(missing_docs)]
#![deny(rustdoc::broken_intra_doc_links)]

/// What extracting a message's attachments came to, as every store keeps it.
pub mod attachment_text;
pub mod fixtures;
pub mod hierarchy;
/// A user's labels and the naming rules every core applies to them.
pub mod labels;
pub mod ledger;
/// Paging a conversation list by time and a second key every store shares.
pub mod page_cursor;
/// Who a conversation is with, in the order the mail arrived.
pub mod participants;
#[cfg(feature = "pg")]
pub mod pg;
/// Search operators, shared by search and rules in every core.
pub mod query;
/// Rules: a saved search and what to do with the mail it finds.
pub mod rules;
/// Which conversations a view shows: triage buckets and the scope a
/// request's folder and category reconcile to, shared by every store.
pub mod scope;
/// Search words and how a query of several combines, for every store.
pub mod search;
pub mod section;
/// Whether a message is the user's own send, decided one way everywhere.
pub mod sent_copy;
/// Claiming the reply to a team conversation, decided the same way by
/// every store.
pub mod shared_reply;
/// Portable [`MailboxStore`] trait — the IMAP/JMAP-shaped abstraction
/// backend implementations must satisfy.
pub mod store;
/// Pure-function helpers for message-ID parsing and thread resolution.
/// No I/O; safe to call from hot paths.
pub mod threading;
/// Store-agnostic data types ([`Mailbox`], [`Message`], [`Inserted`]…) and
/// the `FLAG_*` bitmask constants shared across every backend.
pub mod types;

// Public re-exports for the trait surface and its types.
pub use attachment_text::AttachmentTextState;
pub use store::{MailboxStore, StoreError};
pub use types::{
    ConversationSummary, EmailAnalysisRow, FLAG_ANSWERED, FLAG_DELETED, FLAG_DRAFT, FLAG_FLAGGED,
    FLAG_RECENT, FLAG_SEEN, FlagAction, FlagOp, InsertMessage, Inserted, Mailbox, MailboxStatus,
    Message, MessageMeta, QueryFilter, bitmask_to_maildir_flags, maildir_flags_to_bitmask,
};

// Public re-exports for the PG reference implementation. Programs that
// want to stay backend-agnostic should depend on the trait via
// `&dyn MailboxStore` and avoid touching the PG-specific re-exports below.
#[cfg(feature = "pg")]
pub use pg::{EmailAnalysisInput, PgMailboxStore};
