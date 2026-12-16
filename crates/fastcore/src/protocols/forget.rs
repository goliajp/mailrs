//! The index follows a message file an IMAP EXPUNGE or a POP3 DELE takes
//! away. Without this the file went and its row stayed: the conversation
//! went on listing a message nobody could open, as the SQL core, which
//! deletes the row first, never did.

use std::io;
use std::path::{Path, PathBuf};

use mailrs_mailbox_kevy::Forgotten;

use super::account::FcMailbox;
use super::real::{RealAccount, base_name};
use crate::imap::backend::{self, ImapMessage};

/// What the index knows a file by: its Message-ID (or the id a file
/// without one is given) and its `blob_ref`. Read before the file goes.
pub(super) struct Doomed {
    message_id: String,
    blob_ref: String,
}

impl Doomed {
    pub(super) fn read(mailbox: &FcMailbox, path: &Path) -> io::Result<Self> {
        let base = base_name(path).ok_or_else(|| io::Error::other("invalid message filename"))?;
        let blob_ref = backend::blob_ref_for(mailbox, base);
        let message_id = crate::file_message_id::read(path, &blob_ref)?;
        Ok(Self {
            message_id,
            blob_ref,
        })
    }
}

impl RealAccount {
    /// Take `doomed` out of the index, then remove its file `m`. The other
    /// way round, a failure in between left a row naming a file that was
    /// gone; this way it leaves both, or a file no row names, which
    /// self-heal files again.
    pub(super) fn forget_and_remove(&self, doomed: &Doomed, m: &ImapMessage) -> io::Result<()> {
        self.forget_file(doomed, None)?;
        backend::remove_message(&self.state, &self.user, m)
    }

    /// Take the message out of the index, or point it at another copy
    /// still on disk, and decide what is left of its conversation's
    /// section again. `doomed`'s own file is not looked for.
    pub(super) fn forget_file(
        &self,
        doomed: &Doomed,
        removed_folder: Option<&Path>,
    ) -> io::Result<()> {
        let home = self.home();
        let on_disk = |name: &str| {
            let (dir, id) = mailrs_maildir::locate(&home, name)
                .ok_or_else(|| std::io::Error::other("invalid indexed Maildir reference"))?;
            if Some(dir.path()) == removed_folder {
                return Ok(false);
            }
            if dir.path_of(&id)?.is_some() {
                return Ok(true);
            }
            dir.check_delivery_directories()?;
            Ok(false)
        };
        if let Forgotten::Message { thread_id } = self.state.mailbox.try_forget_message_file(
            &self.user,
            &doomed.message_id,
            &doomed.blob_ref,
            on_disk,
        )? {
            crate::sections::refold(&self.state, &self.user, &thread_id, &home);
        }
        Ok(())
    }

    fn home(&self) -> PathBuf {
        let (local, domain) = self.user.split_once('@').unwrap_or((&self.user, ""));
        self.maildir_root.join(domain).join(local)
    }
}
