//! Keys for the weekly check of message rows whose maildir file cannot be
//! read.

/// The messages found unreadable and not yet seen readable again — hash
/// of `{user}\t{message_id}` → one JSON record, written once when first
/// seen, so a file is reported once however many checks find it.
pub const MISSING_FILES: &[u8] = b"mailrs:missingfiles";

/// The last finished check — hash with [`MISSING_FILES_CHECK_FIELD`], one
/// JSON document written whole. Its time decides when the next is due, so
/// a restart does not start the walk again.
pub const MISSING_FILES_CHECK: &[u8] = b"mailrs:missingfilescheck";

/// Field on [`MISSING_FILES_CHECK`].
pub const MISSING_FILES_CHECK_FIELD: &[u8] = b"last";

/// The field of one message on [`MISSING_FILES`].
pub fn missing_file(user: &str, message_id: &str) -> String {
    format!("{user}\t{message_id}")
}
