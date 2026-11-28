//! A real account: mailboxes are the user's Maildir++ folders, UIDs come
//! from the per-user allocator the web API shares, modseqs and the
//! vanished log live in the embedded kevy.

use std::path::{Path, PathBuf};
use std::sync::Arc;

use mailrs_mail_protocols::backend::{Expunged, Filed, Flag, Message, Result, Selected};

use super::account::{FcMailbox, to_imap, to_message};
use crate::FastcoreState;
use crate::imap::backend;

pub struct RealAccount {
    pub(crate) state: Arc<FastcoreState>,
    pub(crate) user: String,
    pub(crate) maildir_root: PathBuf,
}

/// The base name of a Maildir file, without its `:2,` info.
pub(super) fn base_name(path: &Path) -> Option<&str> {
    path.file_name()
        .and_then(|f| f.to_str())
        .and_then(|f| f.split(':').next())
}

impl RealAccount {
    pub(crate) fn new(state: &Arc<FastcoreState>, user: &str, root: &str) -> Self {
        Self {
            state: state.clone(),
            user: user.into(),
            maildir_root: root.into(),
        }
    }

    pub(super) fn mailboxes(&self) -> Result<Vec<FcMailbox>> {
        Ok(backend::account_mailboxes(
            &self.state,
            &self.maildir_root,
            &self.user,
            true,
        )?)
    }

    pub(crate) fn mailbox_names(&self) -> Result<Vec<String>> {
        Ok(self.mailboxes()?.into_iter().map(|m| m.name).collect())
    }

    pub(crate) fn mailbox(&self, name: &str) -> Result<Option<FcMailbox>> {
        Ok(self
            .mailboxes()?
            .into_iter()
            .find(|m| m.name.eq_ignore_ascii_case(name)))
    }

    pub(super) fn shared_namespace(&self) -> Result<std::fs::File> {
        let lock = std::fs::File::open(self.mailbox_path()?)?;
        lock.lock_shared()?;
        Ok(lock)
    }

    pub(super) fn session_mailbox(&self, name: &str) -> Result<Option<FcMailbox>> {
        if name.eq_ignore_ascii_case("INBOX") {
            return self.mailbox(name);
        }
        let _lock = self.shared_namespace()?;
        let mut found = self.mailbox(name)?;
        if let Some(mailbox) = &mut found {
            mailbox.selected_generation = Some(self.uidvalidity(mailbox)?);
        }
        Ok(found)
    }

    /// Keep CREATE and RENAME outside the check and the operation it protects.
    pub(super) fn with_current_mailboxes<T>(
        &self,
        mailboxes: &[&FcMailbox],
        operation: impl FnOnce() -> Result<T>,
    ) -> Result<T> {
        if mailboxes.iter().all(|m| m.selected_generation.is_none()) {
            return operation();
        }
        let _lock = self.shared_namespace()?;
        for mailbox in mailboxes {
            if let Some(generation) = mailbox.selected_generation
                && self.uidvalidity(mailbox)? != generation
            {
                return Err(mailrs_mail_protocols::backend::Error::Refused(
                    "[NONEXISTENT] mailbox was replaced; select it again".into(),
                ));
            }
        }
        operation()
    }

    pub(crate) fn messages(&self, mailbox: &FcMailbox) -> Result<Vec<Message<PathBuf>>> {
        let entries = match backend::try_list_messages(&self.state, &self.user, mailbox) {
            Ok(entries) => entries,
            // Accounts can sign in before their first message creates the Maildir.
            Err(error)
                if error.kind() == std::io::ErrorKind::NotFound
                    && mailbox.name == "INBOX"
                    && !mailbox.path.try_exists()?
                    && std::fs::metadata(&self.maildir_root)?.is_dir() =>
            {
                if backend::has_maildir_history(&self.state, &self.user)? {
                    return Err(error.into());
                }
                Vec::new()
            }
            Err(error) => return Err(error.into()),
        };
        Ok(entries.into_iter().map(to_message).collect())
    }

    pub(crate) fn select(&self, mailbox: &FcMailbox) -> Result<Selected<PathBuf>> {
        let messages = self.messages(mailbox)?;
        Ok(Selected {
            uidvalidity: self.uidvalidity(mailbox)?,
            uidnext: backend::uid_next(&self.state, &self.user),
            highest_modseq: backend::highest_modseq(&self.state, &self.user),
            // every scan is fresh; no message has been seen by a session
            recent: messages.len() as u32,
            messages,
        })
    }

    /// The file name first, then the modseq, then the index — in that
    /// order, since the file is the authority.
    pub(crate) fn store_flags(&self, m: &Message<PathBuf>, flags: &[Flag]) -> Result<()> {
        let msg = to_imap(m);
        backend::set_flags(&msg, flags)?;
        let modseq = backend::bump_modseq(&self.state, &self.user);
        if let Some(base) = base_name(&msg.path) {
            backend::set_file_modseq(&self.state, &self.user, base, modseq);
        }
        sync_index_after_store(&self.state, &self.user, msg.uid, flags);
        Ok(())
    }

    pub(super) fn uidvalidity(&self, mailbox: &FcMailbox) -> Result<u32> {
        Ok(backend::uidvalidity(
            &self.state,
            &self.user,
            &mailbox.state_name,
            false,
        )?)
    }

    /// The copy carries the message's flags, in its file name and, as an
    /// APPEND's do, in the index.
    pub(crate) fn copy(&self, m: &Message<PathBuf>, to: &FcMailbox) -> Result<Filed> {
        let uidvalidity = self.uidvalidity(to)?;
        let uid = backend::copy_to(&self.state, &self.user, &to_imap(m), to)?;
        self.index_flags(uid, &m.flags);
        Ok(Filed { uidvalidity, uid })
    }

    fn index_flags(&self, uid: u32, flags: &[Flag]) {
        if !flags.is_empty() {
            sync_index_after_store(&self.state, &self.user, uid, flags);
        }
    }

    /// The source copy goes as an EXPUNGE takes it: logged as vanished,
    /// so a QRESYNC client that was not connected learns of it.
    pub(crate) fn move_to(
        &self,
        from: &FcMailbox,
        m: &Message<PathBuf>,
        to: &FcMailbox,
    ) -> Result<Filed> {
        let msg = to_imap(m);
        let uidvalidity = self.uidvalidity(to)?;
        let source = super::forget::Doomed::read(from, &m.key)?;
        let uid = backend::copy_to(&self.state, &self.user, &msg, to)?;
        backend::remove_message(&self.state, &self.user, &msg)?;
        self.forget(&source);
        self.index_flags(uid, &m.flags);
        let ms = backend::bump_modseq(&self.state, &self.user);
        backend::record_vanished(&self.state, &self.user, &from.state_name, m.uid, ms);
        Ok(Filed { uidvalidity, uid })
    }

    /// The audit rows for messages of `conversations` deleted for good by
    /// a password login. A failed write is logged: the files are gone.
    pub(crate) fn audit_deleted(&self, conversations: &[Option<String>], via: &str) {
        use mailrs_core_sidestate::families::audit::{Credential, deleted_forever_each};
        if conversations.is_empty() {
            return;
        }
        let now = chrono::Utc::now().timestamp();
        let written = self.state.net_conn().map(|mut c| {
            deleted_forever_each(
                &mut c,
                &self.user,
                conversations,
                via,
                Credential::PasswordOrAppPassword,
                now,
            )
        });
        match written {
            Some(Ok(())) => {}
            Some(Err(e)) => {
                tracing::warn!(user = %self.user, error = %e, "deletion audit row not written")
            }
            None => {
                tracing::warn!(user = %self.user, "deletion audit row not written: no network store")
            }
        }
    }

    pub(crate) fn expunge(&self, mailbox: &FcMailbox, doomed: &[Message<PathBuf>]) -> Expunged {
        let mut out = Expunged::default();
        let mut deleted = Vec::new();
        for m in doomed {
            let removed = super::forget::Doomed::read(mailbox, &m.key).and_then(|known| {
                let conversation = self.conversation_of(m).ok().flatten();
                backend::remove_message(&self.state, &self.user, &to_imap(m))?;
                Ok((known, conversation))
            });
            match removed {
                Ok((known, conversation)) => {
                    deleted.push(conversation);
                    let ms = backend::bump_modseq(&self.state, &self.user);
                    backend::record_vanished(
                        &self.state,
                        &self.user,
                        &mailbox.state_name,
                        m.uid,
                        ms,
                    );
                    self.forget(&known);
                }
                // removed by someone else in the meantime: gone all the same
                Err(e) if e.kind() == std::io::ErrorKind::NotFound => {
                    if let Err(error) = confirm_message_absent(mailbox, &m.key) {
                        out.failed = Some(error.into());
                        break;
                    }
                }
                Err(e) => {
                    out.failed = Some(e.into());
                    break;
                }
            }
            out.removed.push(m.uid);
        }
        self.audit_deleted(&deleted, "imap");
        out
    }

    /// The flags reach the file name and, as a STORE carries them, the
    /// index.
    pub(crate) fn append(
        &self,
        mailbox: &FcMailbox,
        bytes: &[u8],
        flags: &[Flag],
        internal_date: Option<i64>,
    ) -> Result<Filed> {
        let uidvalidity = self.uidvalidity(mailbox)?;
        let (uid, _) = backend::append(
            &self.state,
            &self.user,
            mailbox,
            bytes,
            flags,
            internal_date,
        )?;
        self.index_flags(uid, flags);
        Ok(Filed { uidvalidity, uid })
    }

    pub(crate) fn vanished_since(&self, mailbox: &FcMailbox, modseq: u64) -> Vec<u32> {
        backend::vanished_since(&self.state, &self.user, &mailbox.state_name, modseq)
    }
}

/// A stale path can mean a flag rename or a detached volume.
fn confirm_message_absent(mailbox: &FcMailbox, path: &Path) -> std::io::Result<()> {
    let base = base_name(path).ok_or_else(|| std::io::Error::other("invalid message filename"))?;
    let dir = mailrs_maildir::Maildir::open(&mailbox.path);
    if dir
        .path_of(&mailrs_maildir::MessageId(base.to_owned()))?
        .is_some()
    {
        return Err(std::io::Error::other(
            "message changed since selection; reopen the mailbox",
        ));
    }
    dir.check_delivery_directories()
}

/// Carry an IMAP `STORE` through to the index, using the same code the
/// core-api flags route runs.
///
/// Without it a message read in an IMAP client stayed unread in the
/// conversation list and the badge, and the engagement signal the ranker
/// learns from was never recorded. Every failure is logged and left: the
/// file name — the authoritative copy — is already written, and an index
/// behind it is the direction a reindex repairs. Failing the command
/// would tell the client the store did not happen when the file says it
/// did.
fn sync_index_after_store(state: &Arc<FastcoreState>, user: &str, uid: u32, merged: &[Flag]) {
    use mailrs_core_api::method::message::{MessageWire, maildir_flags_to_bitmask};

    let Ok(Some(bytes)) = state.mailbox.get_message_by_uid(user, uid) else {
        return;
    };
    let Ok(mut wire) = serde_json::from_slice::<MessageWire>(&bytes) else {
        tracing::warn!(%user, uid, "STORE: wire parse failed; index left behind");
        return;
    };
    let old_flags = wire.flags;
    wire.flags = maildir_flags_to_bitmask(merged);
    if wire.flags == old_flags {
        return;
    }
    let Ok(json) = serde_json::to_vec(&wire) else {
        return;
    };
    if let Err(e) =
        crate::routes::message_ops::sync_index_to_flags(state, user, &wire, &json, old_flags)
    {
        tracing::warn!(err = %e, %user, uid, "STORE: index sync failed");
    }
}
