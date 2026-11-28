//! The Trash and labels for IMAP: which messages belong to conversations in
//! the Trash or under a label, and moving a message's conversation in and
//! out of them.

use std::collections::{HashMap, HashSet};
use std::path::PathBuf;

use mailrs_mail_protocols::backend::{Error, LabelFolder, Message, Result, ShownMessage, Trashed};

use super::account::FcMailbox;
use super::real::{RealAccount, base_name};
use crate::imap::backend;

/// The mailbox a `blob_ref` is filed in: `.Folder/name` or a bare name for
/// INBOX.
fn folder_of(blob_ref: &str) -> &str {
    match blob_ref.strip_prefix('.').and_then(|r| r.split_once('/')) {
        Some((folder, _)) => folder,
        None => "INBOX",
    }
}

/// Far above any mailbox's held count (439 at the most, 2026-08-31) and any
/// account's conversations (41,658 at the most, 2026-11-01), so the whole
/// range is read.
const HELD_CEILING: usize = 1_000_000;

impl RealAccount {
    /// Read from the files of each conversation in the Trash, so only the
    /// mailboxes holding one are listed; with nothing in the Trash, nothing
    /// is. A mailbox named Trash is shown whole. Uids are the user's own
    /// allocator's, with a separate UID for each filed copy in the view.
    pub(crate) fn trashed(&self) -> Result<Trashed<FcMailbox, PathBuf>> {
        let store = &self.state.mailbox;
        let tids = store.trashed_threads(&self.user).map_err(Error::Io)?;
        let mut latest = 0i64;
        for tid in &tids {
            if let Some(row) = store
                .get_thread_for_user(&self.user, tid)
                .map_err(Error::Io)?
            {
                latest = latest.max(row.trashed_at);
            }
        }
        let messages = self.shown(&tids, Some("Trash"))?;
        Ok(Trashed { messages, latest })
    }

    /// The messages of the conversations held for review, wherever they are
    /// filed: off the held range the review screen reads.
    pub(crate) fn held(&self) -> Result<Trashed<FcMailbox, PathBuf>> {
        let filter = mailrs_mailbox_kevy::ListThreadsFilter {
            quarantine: mailrs_mailbox_kevy::QuarantineScope::Only,
            ..Default::default()
        };
        let (rows, _) = self
            .state
            .mailbox
            .list_threads_by_activity(&self.user, &filter, 0, HELD_CEILING)
            .map_err(Error::Io)?;
        let tids: Vec<String> = rows.into_iter().map(|r| r.thread_id).collect();
        Ok(Trashed {
            messages: self.shown(&tids, None)?,
            latest: 0,
        })
    }

    /// The messages of the web's Archived list: All Mail's range, archived
    /// conversations only.
    pub(crate) fn archived(&self) -> Result<Trashed<FcMailbox, PathBuf>> {
        let filter = mailrs_mailbox_kevy::ListThreadsFilter {
            folder: Some("all"),
            archived: true,
            ..Default::default()
        };
        self.listed(&filter)
    }

    /// The messages of the web's All Mail: every conversation but Junk, the
    /// Trash and held mail, archived ones included.
    pub(crate) fn all_mail(&self) -> Result<Trashed<FcMailbox, PathBuf>> {
        let filter = mailrs_mailbox_kevy::ListThreadsFilter {
            folder: Some("all"),
            ..Default::default()
        };
        self.listed(&filter)
    }

    fn listed(
        &self,
        filter: &mailrs_mailbox_kevy::ListThreadsFilter<'_>,
    ) -> Result<Trashed<FcMailbox, PathBuf>> {
        let (rows, _) = self
            .state
            .mailbox
            .list_threads_by_activity(&self.user, filter, 0, HELD_CEILING)
            .map_err(Error::Io)?;
        let tids: Vec<String> = rows.into_iter().map(|r| r.thread_id).collect();
        Ok(Trashed {
            messages: self.shown(&tids, None)?,
            latest: 0,
        })
    }

    /// Archive the message's conversation the way the web does.
    pub(crate) fn set_archived(&self, m: &Message<PathBuf>, archived: bool) -> Result<bool> {
        let Some(tid) = self.conversation_of(m)? else {
            return Ok(false);
        };
        Ok(crate::routes::thread_actions::set_archived_everywhere(
            &self.state,
            &self.user,
            &tid,
            archived,
        ))
    }

    /// Each label with the messages of its conversations not in the Trash.
    pub(crate) fn labels(&self) -> Result<Vec<LabelFolder<FcMailbox, PathBuf>>> {
        let store = &self.state.mailbox;
        let mut out = Vec::new();
        for label in store.labels(&self.user).map_err(Error::Io)? {
            let mut tids = Vec::new();
            for tid in store
                .threads_with_label(&self.user, &label.id)
                .map_err(Error::Io)?
            {
                let row = store
                    .get_thread_for_user(&self.user, &tid)
                    .map_err(Error::Io)?;
                if row.is_some_and(|r| r.trashed_at == 0) {
                    tids.push(tid);
                }
            }
            out.push(LabelFolder {
                messages: self.shown(&tids, None)?,
                id: label.id,
                name: label.name,
            });
        }
        Ok(out)
    }

    /// The messages of `tids`, wherever they are filed, and the whole of
    /// the mailbox named `whole` when there is one.
    fn shown(
        &self,
        tids: &[String],
        whole: Option<&str>,
    ) -> Result<Vec<ShownMessage<FcMailbox, PathBuf>>> {
        let store = &self.state.mailbox;
        let mut files: HashSet<String> = HashSet::new();
        let mut primary_files = HashMap::new();
        for tid in tids {
            for (message_id, uid, blob_ref) in store
                .thread_message_files(&self.user, tid)
                .map_err(Error::Io)?
            {
                // Older mailboxes may only have the primary file indexed.
                if let Some(file) = blob_ref {
                    if let Some(uid) = uid {
                        primary_files.insert(uid, file.clone());
                    }
                    files.insert(file);
                }
                files.extend(store.message_files(&self.user, &message_id)?);
            }
        }
        let folders: HashSet<_> = files.iter().map(|b| folder_of(b)).collect();
        let mut messages = Vec::new();
        if folders.is_empty() && whole.is_none() {
            return Ok(messages);
        }
        for mut mb in self.mailboxes()? {
            let all = whole.is_some_and(|w| mb.name.eq_ignore_ascii_case(w));
            let physical = if mb.name == "INBOX" {
                "INBOX"
            } else {
                mb.path
                    .file_name()
                    .and_then(|n| n.to_str())
                    .and_then(|n| n.strip_prefix('.'))
                    .unwrap_or("")
            };
            if !all && !folders.contains(physical) {
                continue;
            }
            // A message shown through a label, Trash or All Mail retains the
            // generation of its physical mailbox just as a direct SELECT does.
            let _lock = if mb.name == "INBOX" {
                None
            } else {
                let lock = self.shared_namespace()?;
                mb.selected_generation = Some(self.uidvalidity(&mb)?);
                Some(lock)
            };
            for m in self.messages(&mb)? {
                let Some(base) = base_name(&m.key) else {
                    continue;
                };
                let filed = backend::blob_ref_for(&mb, base);
                if all || files.contains(&filed) {
                    messages.push(ShownMessage {
                        mailbox: mb.clone(),
                        uid: store.conversation_file_uid(
                            &self.user,
                            m.uid,
                            &filed,
                            primary_files.get(&m.uid).map(String::as_str),
                        )?,
                        message: m,
                    });
                }
            }
        }
        Ok(messages)
    }

    pub(crate) fn set_label(&self, m: &Message<PathBuf>, id: &str, on: bool) -> Result<bool> {
        let Some(tid) = self.conversation_of(m)? else {
            return Ok(false);
        };
        match self.state.mailbox.set_label(&self.user, id, &tid, on) {
            Ok(()) => Ok(true),
            Err(e) => Err(Error::Store(e.to_string())),
        }
    }

    pub(crate) fn set_trashed(&self, m: &Message<PathBuf>, trashed: bool) -> Result<bool> {
        let Some(tid) = self.conversation_of(m)? else {
            return Ok(false);
        };
        let now = chrono::Utc::now().timestamp();
        self.state
            .mailbox
            .set_trashed(&self.user, &tid, trashed, now)
            .map_err(Error::Io)?;
        Ok(true)
    }

    /// The conversation a message file belongs to: by its uid, and when the
    /// uid index cannot answer (rows indexed with uid 0, which production
    /// has), by the message id the file gives, the way delivery derived it.
    pub(super) fn conversation_of(&self, m: &Message<PathBuf>) -> Result<Option<String>> {
        let store = &self.state.mailbox;
        let thread_of = |bytes: Option<Vec<u8>>| {
            bytes
                .and_then(|b| serde_json::from_slice::<serde_json::Value>(&b).ok())
                .and_then(|w| w["thread_id"].as_str().map(String::from))
                .filter(|t| !t.is_empty())
        };
        let by_uid = store
            .get_message_by_uid(&self.user, m.uid)
            .map_err(Error::Io)?;
        if let Some(tid) = thread_of(by_uid) {
            return Ok(Some(tid));
        }
        let name = m.key.file_name().and_then(|f| f.to_str()).unwrap_or("");
        let Ok(mid) = crate::file_message_id::read(&m.key, name) else {
            return Ok(None);
        };
        let view = store
            .user_message_view(&self.user, &mid)
            .map_err(Error::Io)?;
        Ok(thread_of(view))
    }
}
