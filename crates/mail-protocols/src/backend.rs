//! What a session needs from a core's storage.
//!
//! A core implements [`Directory`] (who may sign in) and [`Account`] (one
//! signed-in user's mailboxes and Sieve script). Every protocol answer is
//! built by the sessions in this crate; an implementation only reads and
//! writes its store, and reports what it could not do as an [`Error`].

use std::future::Future;

pub use mailrs_maildir::Flag;

/// A store failure, or a refusal the client is to be shown verbatim.
#[derive(Debug, thiserror::Error)]
pub enum Error {
    /// Sent after `NO` (`-ERR` in POP3) as is, response code included
    /// (`[READ-ONLY] …`, `[UNAVAILABLE] …`; ManageSieve's in parentheses,
    /// `(TRYLATER) …`).
    #[error("{0}")]
    Refused(String),
    #[error(transparent)]
    Io(#[from] std::io::Error),
    /// A store's own error, as text.
    #[error("{0}")]
    Store(String),
}

pub type Result<T> = std::result::Result<T, Error>;

/// Which listener a sign-in arrived on; a directory may admit different
/// people to each.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Protocol {
    Imap,
    Pop3,
    ManageSieve,
}

/// The accounts a core can sign in.
pub trait Directory: Send + Sync + 'static {
    type Account: Account;

    /// The name the IMAP greeting gives.
    fn hostname(&self) -> String;

    /// `Ok(None)` for wrong credentials.
    fn login(
        &self,
        user: &str,
        password: &str,
        protocol: Protocol,
    ) -> impl Future<Output = Result<Option<Self::Account>>> + Send;

    /// The account `user`, without a password: for a sign-in already
    /// proven another way (an app password). `Ok(None)` when there is no
    /// such account, or it cannot sign in to `protocol`.
    fn open(
        &self,
        user: &str,
        protocol: Protocol,
    ) -> impl Future<Output = Result<Option<Self::Account>>> + Send;

    /// Open for a device whose issuer recorded this principal and mailbox.
    fn open_for_device(
        &self,
        user: &str,
        protocol: Protocol,
        owner: Option<[String; 2]>,
    ) -> impl Future<Output = Result<Option<Self::Account>>> + Send {
        async move {
            if owner.is_some() {
                return Ok(None);
            }
            self.open(user, protocol).await
        }
    }

    /// Where signed-in connections register, so that ending an account's
    /// sign-ins closes them. `None` keeps no registry.
    fn signins(&self) -> Option<&mailrs_auth_guard::signins::Signins> {
        None
    }

    /// Whether an administrator has cleared `account`'s password, for
    /// closing the connections a missed sign-out left open. A store that
    /// cannot be read answers `false`: the connection stays as it was.
    fn password_cleared(&self, account: &str) -> impl Future<Output = bool> + Send {
        let _ = account;
        async { false }
    }

    /// Revalidate live readers after a sign-out notification could have been missed.
    fn must_end_session(&self, account: &str) -> impl Future<Output = bool> + Send {
        self.password_cleared(account)
    }
}

/// One message of a mailbox, as a session sees it.
#[derive(Debug, Clone)]
pub struct Message<K> {
    /// Ascending with `seqno` (RFC 3501 §2.3.1.1), never reused.
    pub uid: u32,
    /// 1-based position in the mailbox, assigned by the store's listing.
    pub seqno: u32,
    pub flags: Vec<Flag>,
    /// Unix seconds.
    pub internal_date: i64,
    pub size: u64,
    /// CONDSTORE modification sequence (RFC 7162).
    pub modseq: u64,
    /// Where the store keeps it.
    pub key: K,
}

/// What SELECT and EXAMINE report.
#[derive(Debug, Clone)]
pub struct Selected<K> {
    pub uidvalidity: u32,
    pub uidnext: u32,
    pub highest_modseq: u64,
    pub recent: u32,
    pub messages: Vec<Message<K>>,
}

impl<K> Selected<K> {
    /// Number of visible messages without the IMAP Seen flag.
    pub fn unseen(&self) -> usize {
        self.messages
            .iter()
            .filter(|m| !m.flags.contains(&Flag::Seen))
            .count()
    }
}

/// Bytes, for GETQUOTA. A `limit` of 0 means there is none.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Quota {
    pub used: u64,
    pub limit: u64,
}

/// The outcome of an EXPUNGE: the uids that are gone, in the order they
/// went, and the failure that stopped the rest.
#[derive(Debug, Default)]
pub struct Expunged {
    pub removed: Vec<u32>,
    pub failed: Option<Error>,
}

/// Where a message was filed by APPEND, COPY or MOVE: the destination's
/// UIDVALIDITY and the uid the message has there (RFC 4315).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Filed {
    pub uidvalidity: u32,
    pub uid: u32,
}

/// A message already in a mailbox with the Message-ID of one being
/// APPENDed.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct FiledCopy {
    pub filed: Filed,
    /// The core filed it for the user's SMTP submission and no copy of the
    /// client's has replaced it yet.
    pub submitted: bool,
}

/// A message shown in a mailbox it is not filed in (`Trash`, a label):
/// where it is filed, and the uid it has where it is shown.
#[derive(Debug, Clone)]
pub struct ShownMessage<M, K> {
    pub mailbox: M,
    /// With the uid it has in `mailbox`.
    pub message: Message<K>,
    /// Unique among every message of this user, so that messages filed in
    /// different mailboxes do not collide where they are shown together.
    pub uid: u32,
}

/// What `Trash` holds now.
#[derive(Debug, Clone)]
pub struct Trashed<M, K> {
    pub messages: Vec<ShownMessage<M, K>>,
    /// Unix seconds the latest conversation went to the Trash, 0 for none.
    /// `Trash`'s UIDVALIDITY follows it: a message joining the Trash keeps
    /// its old uid, below UIDNEXT, and only a new UIDVALIDITY tells a client
    /// to look again.
    pub latest: i64,
}

/// A label as IMAP shows it: a mailbox named after it, holding the messages
/// of the conversations it is on, other than those in the Trash.
#[derive(Debug, Clone)]
pub struct LabelFolder<M, K> {
    pub id: String,
    pub name: String,
    pub messages: Vec<ShownMessage<M, K>>,
}

/// Resolves when the watched mailbox may have changed (IMAP IDLE).
pub trait Watch: Send {
    fn changed(&mut self) -> impl Future<Output = ()> + Send;
}

/// One signed-in user's mail.
pub trait Account: Send + Sync + 'static {
    /// A mailbox the store found by name.
    type Mailbox: Clone + Send + Sync + 'static;
    /// What [`Message::key`] holds.
    type Key: Clone + Send + Sync + 'static;
    type Watch: Watch;

    /// The address the session acts for.
    fn user(&self) -> &str;

    /// `Some(reason)` when this account can change nothing; every
    /// changing command is then answered `NO reason`.
    fn read_only(&self) -> Option<&str> {
        None
    }

    /// Every mailbox name, in the order LIST gives them.
    fn mailbox_names(&self) -> impl Future<Output = Result<Vec<String>>> + Send;

    /// Create a physical mailbox. Existing names, including case variants,
    /// return false without changing the existing mailbox.
    fn create_folder(&self, name: &str) -> impl Future<Output = Result<bool>> + Send;

    /// Rename the user's physical mailbox tree. Return false for a missing source.
    fn rename_folder(&self, _from: &str, _to: &str) -> impl Future<Output = Result<bool>> + Send {
        async { Err(Error::Refused("[CANNOT] folder rename unavailable".into())) }
    }

    /// Remove a personal mailbox, preserving descendants and copies filed elsewhere.
    fn delete_folder(&self, _folder: &Self::Mailbox) -> impl Future<Output = Result<bool>> + Send {
        async {
            Err(Error::Refused(
                "[CANNOT] folder deletion unavailable".into(),
            ))
        }
    }

    /// Canonical folder names explicitly hidden from LSUB by this account.
    fn unsubscribed(&self) -> impl Future<Output = Result<Vec<String>>> + Send;

    fn set_subscribed(
        &self,
        name: &str,
        subscribed: bool,
    ) -> impl Future<Output = Result<()>> + Send;

    /// `name` as a client wrote it; INBOX in any case.
    fn mailbox(&self, name: &str) -> impl Future<Output = Result<Option<Self::Mailbox>>> + Send;

    /// The mailbox's own name, which is what UIDVALIDITY and the
    /// vanished log are kept under.
    fn mailbox_name<'a>(&self, mailbox: &'a Self::Mailbox) -> &'a str;

    fn select(
        &self,
        mailbox: &Self::Mailbox,
    ) -> impl Future<Output = Result<Selected<Self::Key>>> + Send;

    /// The mailbox's messages now, ascending by uid.
    fn messages(
        &self,
        mailbox: &Self::Mailbox,
    ) -> impl Future<Output = Result<Vec<Message<Self::Key>>>> + Send;

    /// `Ok(None)` when the message is gone.
    fn read(
        &self,
        message: &Message<Self::Key>,
    ) -> impl Future<Output = Result<Option<Vec<u8>>>> + Send;

    /// Read through the mailbox selected by the session. Stores with reusable
    /// mailbox names can reject a message from an earlier UIDVALIDITY.
    fn read_from(
        &self,
        _mailbox: &Self::Mailbox,
        message: &Message<Self::Key>,
    ) -> impl Future<Output = Result<Option<Vec<u8>>>> + Send {
        self.read(message)
    }

    /// Replace the message's flags with `flags`.
    fn store_flags(
        &self,
        mailbox: &Self::Mailbox,
        message: &Message<Self::Key>,
        flags: &[Flag],
    ) -> impl Future<Output = Result<()>> + Send;

    fn copy(
        &self,
        from: &Self::Mailbox,
        message: &Message<Self::Key>,
        to: &Self::Mailbox,
    ) -> impl Future<Output = Result<Filed>> + Send;

    fn move_to(
        &self,
        from: &Self::Mailbox,
        message: &Message<Self::Key>,
        to: &Self::Mailbox,
    ) -> impl Future<Output = Result<Filed>> + Send;

    /// Remove `doomed`, highest seqno first.
    fn expunge(
        &self,
        mailbox: &Self::Mailbox,
        doomed: &[Message<Self::Key>],
    ) -> impl Future<Output = Expunged> + Send;

    /// The POP3 UIDL unique-id (RFC 1939 §7).
    fn unique_id(&self, message: &Message<Self::Key>) -> String;

    /// A POP3 deletion: the message leaves the mailbox.
    fn remove(
        &self,
        mailbox: &Self::Mailbox,
        message: &Message<Self::Key>,
    ) -> impl Future<Output = Result<()>> + Send;

    /// This server's authserv-id, the name its receiver writes into
    /// `Authentication-Results:`. An APPENDed message loses any such
    /// header naming it before it is filed. `None` when the server was
    /// not told its name.
    fn authserv_id(&self) -> Option<&str>;

    /// This user's message in `mailbox` with the Message-ID of `bytes`, if
    /// one is there. An APPEND to Sent answers with it, or replaces it
    /// when it is the copy filed for the user's SMTP submission.
    fn filed_copy(
        &self,
        mailbox: &Self::Mailbox,
        bytes: &[u8],
    ) -> impl Future<Output = Result<Option<FiledCopy>>> + Send;

    /// File `bytes`, the client's own copy, in place of `old`, the copy
    /// filed for the submission, which is no longer marked as such. Where
    /// the client's copy now is.
    fn replace_submitted(
        &self,
        mailbox: &Self::Mailbox,
        old: Filed,
        bytes: Vec<u8>,
        flags: Vec<Flag>,
        internal_date: Option<i64>,
    ) -> impl Future<Output = Result<Filed>> + Send;

    /// A new message carrying `flags`.
    fn append(
        &self,
        mailbox: &Self::Mailbox,
        bytes: Vec<u8>,
        flags: Vec<Flag>,
        internal_date: Option<i64>,
    ) -> impl Future<Output = Result<Filed>> + Send;

    /// Uids expunged after `modseq`, ascending (QRESYNC).
    fn vanished_since(
        &self,
        mailbox: &Self::Mailbox,
        modseq: u64,
    ) -> impl Future<Output = Result<Vec<u32>>> + Send;

    fn quota(&self) -> impl Future<Output = Result<Quota>> + Send;

    fn watch(&self, mailbox: &Self::Mailbox) -> Self::Watch;

    /// The messages of the user's conversations in the Trash, wherever they
    /// are filed, and anything filed in a mailbox named Trash.
    fn trashed(&self) -> impl Future<Output = Result<Trashed<Self::Mailbox, Self::Key>>> + Send;

    /// The messages of the user's conversations held for review as
    /// suspected fraud, wherever they are filed. Every core says, so a held
    /// conversation never stays in a client's INBOX.
    fn held(&self) -> impl Future<Output = Result<Trashed<Self::Mailbox, Self::Key>>> + Send;

    /// Move the conversation `message` belongs to into the Trash, or back
    /// out. The message stays where it is filed. `Ok(false)` when it belongs
    /// to no conversation (a file nothing indexed).
    fn set_trashed(
        &self,
        mailbox: &Self::Mailbox,
        message: &Message<Self::Key>,
        trashed: bool,
    ) -> impl Future<Output = Result<bool>> + Send;

    /// The messages of the user's conversations archived out of the Inbox,
    /// wherever they are filed: the web's Archived list (All Mail's range,
    /// archived ones only), so neither the Trash, Junk nor held mail.
    fn archived(&self) -> impl Future<Output = Result<Trashed<Self::Mailbox, Self::Key>>> + Send;

    /// Every message of the web's All Mail: every conversation but those
    /// in Junk, the Trash or held, archived ones included.
    fn all_mail(&self) -> impl Future<Output = Result<Trashed<Self::Mailbox, Self::Key>>> + Send;

    /// Archive the conversation `message` belongs to, or bring it back to
    /// the Inbox, the way the web does. The message stays where it is
    /// filed. `Ok(false)` when it belongs to no conversation.
    fn set_archived(
        &self,
        mailbox: &Self::Mailbox,
        message: &Message<Self::Key>,
        archived: bool,
    ) -> impl Future<Output = Result<bool>> + Send;

    /// The user's labels, each with the messages of its conversations.
    fn labels(
        &self,
    ) -> impl Future<Output = Result<Vec<LabelFolder<Self::Mailbox, Self::Key>>>> + Send;

    /// Put label `id` on the conversation `message` belongs to, or take it
    /// off. `Ok(false)` when the message belongs to no conversation.
    fn set_label(
        &self,
        mailbox: &Self::Mailbox,
        message: &Message<Self::Key>,
        id: &str,
        on: bool,
    ) -> impl Future<Output = Result<bool>> + Send;

    /// The user's Sieve script; `Ok(None)` when there is none.
    fn sieve_script(&self) -> impl Future<Output = Result<Option<String>>> + Send;

    fn put_sieve_script(&self, body: &str) -> impl Future<Output = Result<()>> + Send;

    fn delete_sieve_script(&self) -> impl Future<Output = Result<()>> + Send;
}
