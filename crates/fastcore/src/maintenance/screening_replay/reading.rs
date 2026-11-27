//! Keep at most one raw message in memory while replaying a conversation.

use super::{FastcoreState, Scope};
use mailrs_core_api::method::message::MessageWire;
use std::io;

pub(super) fn visit(
    state: &FastcoreState,
    user: &str,
    tid: &str,
    scope: Scope,
    mut judge: impl FnMut(&str, &[u8]) -> io::Result<()>,
) -> io::Result<()> {
    let mut read = |mid: &str, blob: &str| -> io::Result<()> {
        let raw = crate::maildir_scan::try_read_maildir_file_in(&state.maildir_root, user, blob)?;
        let raw = raw
            .ok_or_else(|| io::Error::new(io::ErrorKind::NotFound, "indexed message is missing"))?;
        judge(mid, &raw)
    };
    let mut newest: Option<(String, MessageWire)> = None;
    for mid in state.mailbox.user_thread_message_ids(user, tid)? {
        let Some(bytes) = state.mailbox.user_message_view(user, &mid)? else {
            continue;
        };
        let wire: MessageWire = serde_json::from_slice(&bytes)?;
        if wire.blob_ref.is_empty() {
            continue;
        }
        match scope {
            Scope::All => read(&mid, &wire.blob_ref)?,
            Scope::Newest
                if newest
                    .as_ref()
                    .is_none_or(|(_, last)| wire.date >= last.date) =>
            {
                newest = Some((mid, wire));
            }
            Scope::Newest => {}
        }
    }
    if let Some((mid, wire)) = newest {
        read(&mid, &wire.blob_ref)?;
    }
    Ok(())
}
