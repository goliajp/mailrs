//! A signed-in fastcore user: a real account, or a mock namespace that
//! can only be read.

use std::path::PathBuf;

use mailrs_mail_protocols::backend::{
    Account, Error, Expunged, Filed, FiledCopy, Flag, LabelFolder, Message, Quota, Result,
    Selected, Trashed,
};

use super::mock::MockAccount;
use super::real::RealAccount;
use super::watch::FeedWatch;
use crate::imap::backend::{self, ImapMessage, MailboxInfo};

pub enum FastcoreAccount {
    Real(RealAccount),
    Mock(MockAccount),
}

pub(crate) type FcMailbox = MailboxInfo;

pub(crate) const MOCK_READ_ONLY: &str = "[READ-ONLY] mock mailboxes are read-only";

fn refused<T>() -> Result<T> {
    Err(Error::Refused(MOCK_READ_ONLY.into()))
}

pub(crate) fn to_message(m: ImapMessage) -> Message<PathBuf> {
    Message {
        uid: m.uid,
        seqno: m.seqno,
        flags: m.flags,
        internal_date: m.internal_date,
        size: m.size,
        modseq: m.modseq,
        key: m.path,
    }
}

pub(crate) fn to_imap(m: &Message<PathBuf>) -> ImapMessage {
    ImapMessage {
        uid: m.uid,
        seqno: m.seqno,
        path: m.key.clone(),
        flags: m.flags.clone(),
        internal_date: m.internal_date,
        size: m.size,
        modseq: m.modseq,
    }
}

/// The message file; `None` when it is gone.
fn read_file(m: &Message<PathBuf>) -> Result<Option<Vec<u8>>> {
    match std::fs::read(&m.key) {
        Ok(b) => Ok(Some(b)),
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(None),
        Err(e) => Err(e.into()),
    }
}

impl Account for FastcoreAccount {
    type Mailbox = FcMailbox;
    type Key = PathBuf;
    type Watch = FeedWatch;

    fn user(&self) -> &str {
        match self {
            Self::Real(a) => &a.user,
            Self::Mock(a) => &a.user,
        }
    }

    fn read_only(&self) -> Option<&str> {
        match self {
            Self::Real(_) => None,
            Self::Mock(_) => Some(MOCK_READ_ONLY),
        }
    }

    async fn create_folder(&self, name: &str) -> Result<bool> {
        let Self::Real(account) = self else {
            return refused();
        };
        account.create_folder(name)
    }

    async fn delete_folder(&self, folder: &FcMailbox) -> Result<bool> {
        let Self::Real(account) = self else {
            return refused();
        };
        account.delete_personal_folder(folder)
    }

    async fn rename_folder(&self, from: &str, to: &str) -> Result<bool> {
        let Self::Real(account) = self else {
            return refused();
        };
        account.rename_folder(from, to)
    }

    async fn unsubscribed(&self) -> Result<Vec<String>> {
        let Self::Real(account) = self else {
            return Ok(Vec::new());
        };
        let key = mailrs_mailbox_kevy::keys::imap_unsubscribed(&account.user);
        let members = account
            .state
            .mailbox
            .store_ref()
            .smembers(key.as_bytes())
            .map_err(std::io::Error::other)?;
        members
            .into_iter()
            .map(|name| String::from_utf8(name).map_err(|e| Error::Store(e.to_string())))
            .collect()
    }

    async fn set_subscribed(&self, name: &str, subscribed: bool) -> Result<()> {
        let Self::Real(account) = self else {
            return refused();
        };
        let store = account.state.mailbox.store_ref();
        let key = mailrs_mailbox_kevy::keys::imap_unsubscribed(&account.user);
        if subscribed {
            store.srem(key.as_bytes(), &[name.as_bytes()])
        } else {
            store.sadd(key.as_bytes(), &[name.as_bytes()])
        }
        .map_err(std::io::Error::other)?;
        Ok(())
    }

    async fn mailbox_names(&self) -> Result<Vec<String>> {
        match self {
            Self::Real(a) => a.mailbox_names(),
            Self::Mock(_) => Ok(vec!["INBOX".into()]),
        }
    }

    async fn mailbox(&self, name: &str) -> Result<Option<FcMailbox>> {
        match self {
            Self::Real(a) => a.session_mailbox(name),
            Self::Mock(a) => a.mailbox(name).map(Some),
        }
    }

    fn mailbox_name<'a>(&self, mailbox: &'a FcMailbox) -> &'a str {
        &mailbox.name
    }

    async fn select(&self, mailbox: &FcMailbox) -> Result<Selected<PathBuf>> {
        match self {
            Self::Real(a) => a.with_current_mailboxes(&[mailbox], || a.select(mailbox)),
            Self::Mock(a) => a.select().await,
        }
    }

    async fn messages(&self, mailbox: &FcMailbox) -> Result<Vec<Message<PathBuf>>> {
        match self {
            Self::Real(a) => a.with_current_mailboxes(&[mailbox], || a.messages(mailbox)),
            Self::Mock(a) => Ok(a.select().await?.messages),
        }
    }

    async fn read(&self, message: &Message<PathBuf>) -> Result<Option<Vec<u8>>> {
        read_file(message)
    }

    async fn read_from(
        &self,
        mailbox: &FcMailbox,
        m: &Message<PathBuf>,
    ) -> Result<Option<Vec<u8>>> {
        match self {
            Self::Real(a) => a.with_current_mailboxes(&[mailbox], || read_file(m)),
            Self::Mock(_) => read_file(m),
        }
    }

    async fn store_flags(
        &self,
        mailbox: &FcMailbox,
        m: &Message<PathBuf>,
        flags: &[Flag],
    ) -> Result<()> {
        match self {
            Self::Real(a) => a.with_current_mailboxes(&[mailbox], || a.store_flags(m, flags)),
            Self::Mock(_) => refused(),
        }
    }

    async fn copy(&self, from: &FcMailbox, m: &Message<PathBuf>, to: &FcMailbox) -> Result<Filed> {
        match self {
            Self::Real(a) => a.with_current_mailboxes(&[from, to], || a.copy(m, to)),
            Self::Mock(_) => refused(),
        }
    }

    async fn move_to(
        &self,
        from: &FcMailbox,
        m: &Message<PathBuf>,
        to: &FcMailbox,
    ) -> Result<Filed> {
        match self {
            Self::Real(a) => a.with_current_mailboxes(&[from, to], || a.move_to(from, m, to)),
            Self::Mock(_) => refused(),
        }
    }

    async fn expunge(&self, mailbox: &FcMailbox, doomed: &[Message<PathBuf>]) -> Expunged {
        match self {
            Self::Real(a) => a
                .with_current_mailboxes(&[mailbox], || Ok(a.expunge(mailbox, doomed)))
                .unwrap_or_else(|error| Expunged {
                    removed: Vec::new(),
                    failed: Some(error),
                }),
            Self::Mock(_) => Expunged {
                removed: Vec::new(),
                failed: refused::<()>().err(),
            },
        }
    }

    /// The Maildir unique name: the file name without its `:2,` flags,
    /// which change whenever the message is read or flagged.
    fn unique_id(&self, m: &Message<PathBuf>) -> String {
        let name = m.key.file_name().map(|f| f.to_string_lossy());
        match name {
            Some(name) => name
                .split_once(":2,")
                .map_or(&*name, |(u, _)| u)
                .to_string(),
            None => m.uid.to_string(),
        }
    }

    fn authserv_id(&self) -> Option<&str> {
        match self {
            Self::Real(a) => a.state.authserv_id.as_deref(),
            // read-only: nothing is ever appended to a mock mailbox
            Self::Mock(_) => None,
        }
    }

    async fn remove(&self, mailbox: &FcMailbox, m: &Message<PathBuf>) -> Result<()> {
        match self {
            Self::Real(a) => {
                let known = super::forget::Doomed::read(mailbox, &m.key)?;
                let conversation = a.conversation_of(m).ok().flatten();
                backend::remove_message(&a.state, &a.user, &to_imap(m))?;
                a.forget(&known);
                a.audit_deleted(&[conversation], "pop3");
                Ok(())
            }
            Self::Mock(_) => refused(),
        }
    }

    async fn filed_copy(&self, mailbox: &FcMailbox, bytes: &[u8]) -> Result<Option<FiledCopy>> {
        match self {
            Self::Real(a) => a.with_current_mailboxes(&[mailbox], || a.filed_copy(mailbox, bytes)),
            Self::Mock(_) => Ok(None),
        }
    }

    async fn replace_submitted(
        &self,
        mailbox: &FcMailbox,
        old: Filed,
        bytes: Vec<u8>,
        flags: Vec<Flag>,
        internal_date: Option<i64>,
    ) -> Result<Filed> {
        match self {
            Self::Real(a) => a.with_current_mailboxes(&[mailbox], || {
                a.replace_submitted(mailbox, old, &bytes, &flags, internal_date)
            }),
            Self::Mock(_) => refused(),
        }
    }

    async fn append(
        &self,
        mailbox: &FcMailbox,
        bytes: Vec<u8>,
        flags: Vec<Flag>,
        internal_date: Option<i64>,
    ) -> Result<Filed> {
        match self {
            Self::Real(a) => a.with_current_mailboxes(&[mailbox], || {
                a.append(mailbox, &bytes, &flags, internal_date)
            }),
            Self::Mock(_) => refused(),
        }
    }

    async fn vanished_since(&self, mailbox: &FcMailbox, modseq: u64) -> Result<Vec<u32>> {
        match self {
            Self::Real(a) => Ok(a.vanished_since(mailbox, modseq)),
            Self::Mock(_) => Ok(Vec::new()),
        }
    }

    async fn quota(&self) -> Result<Quota> {
        let state = match self {
            Self::Real(a) => &a.state,
            Self::Mock(a) => &a.state,
        };
        let (limit, used) = match state.net_conn() {
            Some(mut c) => crate::live_sync::quota_read_on(&mut c, self.user()),
            None => (0, 0),
        };
        Ok(Quota {
            used: used.max(0) as u64,
            limit: limit.max(0) as u64,
        })
    }

    async fn trashed(&self) -> Result<Trashed<FcMailbox, PathBuf>> {
        match self {
            Self::Real(a) => a.trashed(),
            Self::Mock(_) => Ok(Trashed {
                messages: Vec::new(),
                latest: 0,
            }),
        }
    }

    async fn held(&self) -> Result<Trashed<FcMailbox, PathBuf>> {
        match self {
            Self::Real(a) => a.held(),
            // the mock namespace holds nothing
            Self::Mock(_) => Ok(Trashed {
                messages: Vec::new(),
                latest: 0,
            }),
        }
    }

    async fn archived(&self) -> Result<Trashed<FcMailbox, PathBuf>> {
        match self {
            Self::Real(a) => a.archived(),
            Self::Mock(_) => Ok(Trashed {
                messages: Vec::new(),
                latest: 0,
            }),
        }
    }

    async fn all_mail(&self) -> Result<Trashed<FcMailbox, PathBuf>> {
        match self {
            Self::Real(a) => a.all_mail(),
            Self::Mock(_) => Ok(Trashed {
                messages: Vec::new(),
                latest: 0,
            }),
        }
    }

    async fn set_archived(
        &self,
        mailbox: &FcMailbox,
        m: &Message<PathBuf>,
        archived: bool,
    ) -> Result<bool> {
        match self {
            Self::Real(a) => a.with_current_mailboxes(&[mailbox], || a.set_archived(m, archived)),
            Self::Mock(_) => refused(),
        }
    }

    async fn set_trashed(
        &self,
        mailbox: &FcMailbox,
        m: &Message<PathBuf>,
        trashed: bool,
    ) -> Result<bool> {
        match self {
            Self::Real(a) => a.with_current_mailboxes(&[mailbox], || a.set_trashed(m, trashed)),
            Self::Mock(_) => refused(),
        }
    }

    async fn labels(&self) -> Result<Vec<LabelFolder<FcMailbox, PathBuf>>> {
        match self {
            Self::Real(a) => a.labels(),
            Self::Mock(_) => Ok(Vec::new()),
        }
    }

    async fn set_label(
        &self,
        mailbox: &FcMailbox,
        m: &Message<PathBuf>,
        id: &str,
        on: bool,
    ) -> Result<bool> {
        match self {
            Self::Real(a) => a.with_current_mailboxes(&[mailbox], || a.set_label(m, id, on)),
            Self::Mock(_) => refused(),
        }
    }

    fn watch(&self, _: &FcMailbox) -> FeedWatch {
        match self {
            Self::Real(a) => FeedWatch::new(a.state.clone(), &a.user),
            Self::Mock(_) => FeedWatch::never(),
        }
    }

    async fn sieve_script(&self) -> Result<Option<String>> {
        match self {
            Self::Real(a) => Ok(super::sieve::load_script(&a.state, &a.user)?),
            Self::Mock(_) => refused(),
        }
    }

    async fn put_sieve_script(&self, body: &str) -> Result<()> {
        match self {
            Self::Real(a) => match super::sieve::store_script(&a.state, &a.user, body)? {
                mailrs_intake::sieve_policy::Stored::Stored => Ok(()),
                mailrs_intake::sieve_policy::Stored::Refused(why) => Err(Error::Refused(why)),
            },
            Self::Mock(_) => refused(),
        }
    }

    async fn delete_sieve_script(&self) -> Result<()> {
        match self {
            Self::Real(a) => Ok(super::sieve::delete_script(&a.state, &a.user)?),
            Self::Mock(_) => refused(),
        }
    }
}
