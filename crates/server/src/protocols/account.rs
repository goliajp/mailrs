//! One user's mail in the SQL store: mailbox and message rows in
//! [`PgMailboxStore`], bodies in the user's Maildir, read and written
//! through the [`MessageStore`] seam.

use std::sync::Arc;

use mailrs_mail_protocols::backend::{
    Account, Error, Expunged, Filed, FiledCopy, Flag, LabelFolder, Message, Quota, Result,
    Selected, Trashed,
};
use mailrs_mailbox::{
    FLAG_DELETED, Mailbox, MessageMeta, PgMailboxStore, bitmask_to_maildir_flags,
    maildir_flags_to_bitmask,
};

use super::PgDirectory;
use super::watch::BusWatch;
use crate::domain_store::DomainStore;
use crate::event_bus::EventBus;
use crate::message_store::MessageStore;
use crate::sieve_store;

mod archive;
mod filing;
mod submitted;
mod trash;

pub(crate) struct PgAccount {
    user: String,
    mailbox: Arc<PgMailboxStore>,
    domain: Option<Arc<DomainStore>>,
    message_store: Arc<dyn MessageStore>,
    events: EventBus,
    maildir_root: String,
    net_url: Option<String>,
    /// `MAILRS_HOSTNAME`, lowercased; empty when unset.
    authserv: String,
}

fn store<E: std::fmt::Display>(e: E) -> Error {
    Error::Store(e.to_string())
}

/// The copy of `m` in `to`; `None` when `m` was gone.
pub(super) fn filed(to: &Mailbox, uid: Option<u32>, m: &Message<String>) -> Result<Filed> {
    let uid = uid.ok_or_else(|| Error::Store(format!("message {} is gone", m.uid)))?;
    Ok(Filed {
        uidvalidity: to.uidvalidity,
        uid,
    })
}

fn to_message(seqno: u32, m: MessageMeta) -> Message<String> {
    Message {
        uid: m.uid,
        seqno,
        flags: bitmask_to_maildir_flags(m.flags),
        internal_date: m.internal_date,
        size: u64::from(m.size),
        modseq: m.modseq,
        key: m.maildir_id,
    }
}

impl PgAccount {
    pub(super) fn new(dir: &PgDirectory, user: &str) -> Self {
        Self {
            user: user.to_string(),
            mailbox: dir.mailbox.clone(),
            domain: dir.domain.clone(),
            message_store: dir.message_store.clone(),
            events: dir.events.clone(),
            maildir_root: dir.maildir_root.clone(),
            net_url: dir.net_url.clone(),
            authserv: dir.hostname.trim().to_ascii_lowercase(),
        }
    }

    pub(crate) fn from_core(state: &crate::core_rpc::CoreRpcState, user: &str) -> Self {
        Self {
            user: user.to_owned(),
            mailbox: state.mailbox.clone(),
            domain: Some(state.domain.clone()),
            message_store: crate::message_store::default_store(),
            events: state.event_bus.clone(),
            maildir_root: state.maildir_root.clone(),
            net_url: state.net_url.clone(),
            authserv: state.authserv_id.clone().unwrap_or_default(),
        }
    }

    /// INBOX first, then by name, as fastcore lists them.
    async fn mailboxes(&self) -> Result<Vec<Mailbox>> {
        let mut all = self
            .mailbox
            .list_mailboxes(&self.user)
            .await
            .map_err(store)?;
        all.sort_by(|a, b| (a.name != "INBOX", &a.name).cmp(&(b.name != "INBOX", &b.name)));
        Ok(all)
    }
}

impl Account for PgAccount {
    type Mailbox = Mailbox;
    type Key = String;
    type Watch = BusWatch;

    fn user(&self) -> &str {
        &self.user
    }

    async fn create_folder(&self, name: &str) -> Result<bool> {
        self.mailbox
            .create_imap_folder(&self.user, name)
            .await
            .map_err(store)
    }

    async fn rename_folder(&self, from: &str, to: &str) -> Result<bool> {
        self.mailbox
            .rename_mailbox(&self.user, from, to)
            .await
            .map_err(store)
    }

    async fn delete_folder(&self, folder: &Mailbox) -> Result<bool> {
        let removed = self
            .mailbox
            .delete_folder_row(&self.user, &folder.name, Some(folder.id))
            .await
            .map_err(store)?;
        if let Err(error) = crate::body::finish_folder_cleanup(
            &self.mailbox,
            &self.maildir_root,
            &self.user,
            self.net_url.as_deref(),
        )
        .await
        {
            tracing::warn!(%error, user = %self.user, "folder removed; body cleanup pending");
        }
        Ok(removed)
    }

    async fn unsubscribed(&self) -> Result<Vec<String>> {
        sqlx::query_scalar("SELECT folder FROM imap_unsubscribed WHERE account_address = $1")
            .bind(&self.user)
            .fetch_all(self.mailbox.pool())
            .await
            .map_err(store)
    }

    async fn set_subscribed(&self, name: &str, subscribed: bool) -> Result<()> {
        let sql = if subscribed {
            "DELETE FROM imap_unsubscribed WHERE account_address = $1 AND folder = $2"
        } else {
            "INSERT INTO imap_unsubscribed (account_address, folder) VALUES ($1,$2) ON CONFLICT DO NOTHING"
        };
        sqlx::query(sql)
            .bind(&self.user)
            .bind(name)
            .execute(self.mailbox.pool())
            .await
            .map_err(store)?;
        Ok(())
    }

    async fn mailbox_names(&self) -> Result<Vec<String>> {
        Ok(self
            .mailboxes()
            .await?
            .into_iter()
            .map(|m| m.name)
            .collect())
    }

    /// INBOX in any case; the others as named, ignoring case.
    async fn mailbox(&self, name: &str) -> Result<Option<Mailbox>> {
        let all = self.mailboxes().await?;
        Ok(all.into_iter().find(|m| m.name.eq_ignore_ascii_case(name)))
    }

    fn mailbox_name<'a>(&self, mailbox: &'a Mailbox) -> &'a str {
        &mailbox.name
    }

    async fn select(&self, mailbox: &Mailbox) -> Result<Selected<String>> {
        // the row as it is now: uidnext and modseq move with every arrival
        let current = self
            .mailbox
            .get_mailbox_by_id(mailbox.id)
            .await
            .map_err(store)?
            .ok_or_else(|| Error::Store(format!("mailbox {} is gone", mailbox.name)))?;
        let messages = self.messages(&current).await?;
        Ok(Selected {
            uidvalidity: current.uidvalidity,
            uidnext: current.uidnext,
            highest_modseq: current.highest_modseq,
            // as fastcore: no message has been seen by a session yet
            recent: messages.len() as u32,
            messages,
        })
    }

    async fn messages(&self, mailbox: &Mailbox) -> Result<Vec<Message<String>>> {
        let rows = self
            .mailbox
            .list_messages(mailbox.id, 0, u32::MAX)
            .await
            .map_err(store)?;
        Ok((1u32..).zip(rows).map(|(n, m)| to_message(n, m)).collect())
    }

    async fn read(&self, message: &Message<String>) -> Result<Option<Vec<u8>>> {
        let store = self.message_store.as_ref();
        Ok(crate::body::read(store, &self.maildir_root, &self.user, &message.key).await?)
    }

    async fn store_flags(
        &self,
        mailbox: &Mailbox,
        m: &Message<String>,
        flags: &[Flag],
    ) -> Result<()> {
        let bits = maildir_flags_to_bitmask(flags);
        self.mailbox
            .update_flags(mailbox.id, m.uid, bits)
            .await
            .map_err(store)?;
        Ok(())
    }

    async fn copy(&self, from: &Mailbox, m: &Message<String>, to: &Mailbox) -> Result<Filed> {
        self.file(from, m, to, false).await
    }

    async fn move_to(&self, from: &Mailbox, m: &Message<String>, to: &Mailbox) -> Result<Filed> {
        self.file(from, m, to, true).await
    }

    /// The rows of `doomed` go, and no others, and each takes its body with
    /// it: every row has a body of its own.
    async fn expunge(&self, mailbox: &Mailbox, doomed: &[Message<String>]) -> Expunged {
        let convs = self.conversations_of(mailbox, doomed).await;
        let uids: Vec<u32> = doomed.iter().map(|m| m.uid).collect();
        let removed = match self.mailbox.expunge_uids(mailbox.id, &uids).await {
            Ok(removed) => removed,
            Err(e) => {
                return Expunged {
                    removed: Vec::new(),
                    failed: Some(store(e)),
                };
            }
        };
        let gone: Vec<Option<String>> = doomed
            .iter()
            .zip(convs)
            .filter(|(m, _)| removed.contains(&m.uid))
            .map(|(_, c)| c)
            .collect();
        self.audit_deleted(&gone, "imap");
        let failed = self.remove_bodies(doomed, &removed).await.err();
        Expunged { removed, failed }
    }

    /// The uid, which a message keeps for as long as it is in INBOX.
    fn unique_id(&self, m: &Message<String>) -> String {
        m.uid.to_string()
    }

    fn authserv_id(&self) -> Option<&str> {
        Some(self.authserv.as_str()).filter(|a| !a.is_empty())
    }

    async fn remove(&self, mailbox: &Mailbox, m: &Message<String>) -> Result<()> {
        let convs = self
            .conversations_of(mailbox, std::slice::from_ref(m))
            .await;
        self.mailbox
            .add_flags(mailbox.id, m.uid, FLAG_DELETED)
            .await
            .map_err(store)?;
        let removed = self
            .mailbox
            .expunge_uids(mailbox.id, &[m.uid])
            .await
            .map_err(store)?;
        if !removed.is_empty() {
            self.audit_deleted(&convs, "pop3");
        }
        self.remove_bodies(std::slice::from_ref(m), &removed).await
    }

    async fn filed_copy(&self, mailbox: &Mailbox, bytes: &[u8]) -> Result<Option<FiledCopy>> {
        self.copy_filed(mailbox, bytes).await
    }

    async fn replace_submitted(
        &self,
        mailbox: &Mailbox,
        old: Filed,
        bytes: Vec<u8>,
        flags: Vec<Flag>,
        internal_date: Option<i64>,
    ) -> Result<Filed> {
        self.replace_filed(mailbox, old, &bytes, &flags, internal_date)
            .await
    }

    async fn append(
        &self,
        mailbox: &Mailbox,
        bytes: Vec<u8>,
        flags: Vec<Flag>,
        internal_date: Option<i64>,
    ) -> Result<Filed> {
        let uid = self
            .deliver(
                mailbox,
                &bytes,
                maildir_flags_to_bitmask(&flags),
                internal_date,
            )
            .await?;
        Ok(Filed {
            uidvalidity: mailbox.uidvalidity,
            uid,
        })
    }

    /// No log of expunged uids is kept, so QRESYNC never reports any.
    async fn vanished_since(&self, _: &Mailbox, _: u64) -> Result<Vec<u32>> {
        Ok(Vec::new())
    }

    /// The limit and the usage counter in the shared store, where the
    /// receiver enforces them and fastcore reads them too; no store reads
    /// as no quota.
    async fn quota(&self) -> Result<Quota> {
        let conn = self
            .net_url
            .as_deref()
            .and_then(|url| kevy_client::Connection::connect(url).ok());
        let (limit, used) = match conn {
            Some(mut c) => mailrs_intake::live_sync::quota_read_on(&mut c, &self.user),
            None => (0, 0),
        };
        Ok(Quota {
            used: used.max(0) as u64,
            limit: limit.max(0) as u64,
        })
    }

    async fn trashed(&self) -> Result<Trashed<Mailbox, String>> {
        self.trashed_view().await
    }

    async fn held(&self) -> Result<Trashed<Mailbox, String>> {
        self.held_view().await
    }

    async fn archived(&self) -> Result<Trashed<Mailbox, String>> {
        self.archived_view().await
    }

    async fn all_mail(&self) -> Result<Trashed<Mailbox, String>> {
        self.all_mail_view().await
    }

    async fn set_archived(
        &self,
        mailbox: &Mailbox,
        m: &Message<String>,
        archived: bool,
    ) -> Result<bool> {
        self.set_archived_thread(mailbox, m, archived).await
    }

    async fn set_trashed(
        &self,
        mailbox: &Mailbox,
        m: &Message<String>,
        trashed: bool,
    ) -> Result<bool> {
        self.set_trashed_thread(mailbox, m, trashed).await
    }

    async fn labels(&self) -> Result<Vec<LabelFolder<Mailbox, String>>> {
        self.labels_view().await
    }

    async fn set_label(
        &self,
        mailbox: &Mailbox,
        m: &Message<String>,
        id: &str,
        on: bool,
    ) -> Result<bool> {
        self.set_label_thread(mailbox, m, id, on).await
    }

    fn watch(&self, _: &Mailbox) -> BusWatch {
        BusWatch::new(&self.events, &self.user)
    }

    async fn sieve_script(&self) -> Result<Option<String>> {
        Ok(sieve_store::get_at(self.net_url()?, &self.user)?)
    }

    async fn put_sieve_script(&self, body: &str) -> Result<()> {
        let domains = self.local_domains().await?;
        match sieve_store::set_at(self.net_url()?, &self.user, body, &domains)? {
            mailrs_intake::sieve_policy::Stored::Stored => Ok(()),
            mailrs_intake::sieve_policy::Stored::Refused(why) => Err(Error::Refused(why)),
        }
    }

    async fn delete_sieve_script(&self) -> Result<()> {
        sieve_store::delete_at(self.net_url()?, &self.user)?;
        Ok(())
    }
}

impl PgAccount {
    /// Our domains, as the drain counts them: `MAILRS_LOCAL_DOMAINS` and
    /// the domain store's.
    async fn local_domains(&self) -> Result<Vec<String>> {
        let names = match &self.domain {
            Some(d) => d.domain_names().await.map_err(store)?,
            None => Vec::new(),
        };
        let cache = mailrs_intake::domains::LocalDomainsCache::default();
        Ok(cache.get(move || Ok(names)).to_vec())
    }

    /// The network kevy holding the script, which every reader of it shares.
    fn net_url(&self) -> Result<&str> {
        Ok(self
            .net_url
            .as_deref()
            .ok_or_else(sieve_store::unreachable)?)
    }
}
