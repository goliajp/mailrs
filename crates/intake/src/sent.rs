//! The sender's own copy of a message they sent, filed by the core that
//! owns their mailbox.
//!
//! The copy is written into the Sent folder and then indexed exactly like
//! an arriving message the user wrote: the same derived facts, the same
//! side effects (usage, contacts, realtime), the same store writes. The
//! only difference is that it is the user's own whatever its `From:` says,
//! since a send-as address is still the user writing.

use mailrs_maildir::Maildir;
use std::io;

use kevy_client::Connection;

use crate::arrival::{Arrival, Threads, derive};
use crate::maildir::ensure_maildir;

pub use mailrs_mailbox::sent_copy::SENT_FOLDER;

/// Contacts kept per user; the least recently written-to are dropped past it.
const CONTACTS_CAP: usize = 2000;

/// A core's store, as filing a sent copy or an imported message writes to it.
pub trait SentStore: Threads {
    fn maildir_root(&self) -> &str;
    /// Physical Maildir component for the user's Sent folder.
    fn sent_subfolder(&self, _user: &str) -> io::Result<String> {
        Ok(SENT_FOLDER.into())
    }
    fn open_inbox(&self, user: &str) -> io::Result<Maildir> {
        let root = self.maildir_root();
        let path = crate::maildir::mailbox_dir(root, user).ok_or_else(|| {
            io::Error::new(io::ErrorKind::InvalidInput, "invalid mailbox address")
        })?;
        if !ensure_maildir(root, user) {
            return Err(io::Error::other(format!("no maildir for {user}")));
        }
        Maildir::create(path)
    }
    fn open_sent(&self, user: &str) -> io::Result<(String, Maildir)> {
        let component = self.sent_subfolder(user)?;
        let inbox = self.open_inbox(user)?;
        let folder = Maildir::create(inbox.path().join(&component))?;
        Ok((component, folder))
    }
    /// Hold the destination stable through delivery, indexing and the move to cur/.
    fn open_sent_delivery(
        &self,
        user: &str,
    ) -> io::Result<(String, Maildir, Option<std::fs::File>)> {
        let (component, folder) = self.open_sent(user)?;
        Ok((component, folder, None))
    }
    fn net_conn(&self) -> Option<Connection>;
    /// This server's authserv-id, the name its receiver writes into
    /// `Authentication-Results:`; `None` when it was not told its name.
    fn authserv_id(&self) -> Option<&str>;
    /// Index the arrival `a`, already written as `blob_ref`, as the
    /// user's own message.
    fn index_own(&self, user: &str, blob_ref: &str, body: &[u8], a: &Arrival<'_>)
    -> io::Result<()>;
    /// Index the arrival `a`, already written into INBOX as `blob_ref`, as
    /// a message the user received (`crate::import`), holding it as the
    /// delivery path does when `fraud_verdict` says so.
    fn index_arrival(
        &self,
        user: &str,
        blob_ref: &str,
        body: &[u8],
        a: &Arrival<'_>,
        fraud_verdict: Option<&str>,
    ) -> io::Result<()>;
}

/// Where a filed copy landed.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Filed {
    pub thread_id: String,
    pub message_id: String,
    /// `.Sent/<file>`, resolvable by `mailrs_maildir::locate`.
    pub blob_ref: String,
}

/// File `body`, a Sent message brought over from another mailbox, as
/// [`file()`] does. An import stops at the quota as an imported Inbox does
/// (`crate::import::file`); sending never does.
pub fn file_imported<S: SentStore + ?Sized>(
    core: &S,
    user: &str,
    body: &[u8],
    recipients: &[String],
) -> io::Result<Filed> {
    // read from the core's own side state, as every other write here is
    let over = core.net_conn().is_some_and(|mut c| {
        let (limit, used) = crate::live_sync::quota_read_on(&mut c, user);
        limit > 0 && used >= limit
    });
    if over {
        return Err(io::Error::new(
            io::ErrorKind::QuotaExceeded,
            format!("{user} is over quota"),
        ));
    }
    file(core, user, body, recipients)
}

/// File `body` as `user`'s sent copy. `recipients` is the envelope (To,
/// Cc and Bcc): the Bcc addresses are not in the bytes, and every one of
/// them joins the user's contacts.
///
/// The copy counts against the quota but is never refused by it: a send
/// always goes out with its copy filed, and the usage can pass the quota.
pub fn file<S: SentStore + ?Sized>(
    core: &S,
    user: &str,
    body: &[u8],
    recipients: &[String],
) -> io::Result<Filed> {
    let body = &*without_forged_results(core, body);
    let (subfolder, md, namespace_lock) = core.open_sent_delivery(user)?;
    let id = md.deliver(body)?;
    let blob_ref = format!("{subfolder}/{}", id.0);
    let mut a = derive(
        core,
        core.net_conn(),
        user,
        &blob_ref,
        body,
        "Sent",
        core.authserv_id(),
    );
    a.is_own = true;
    crate::effects::before_store(core.net_conn(), user, &a, body.len());
    core.index_own(user, &blob_ref, body, &a)?;
    crate::effects::after_store(core.net_conn(), user, &a, false, false);
    // read on disk too, for IMAP clients reading the folder
    md.mark_processed(&id, &[mailrs_maildir::Flag::Seen])?;
    drop(namespace_lock);
    if let Some(mut conn) = core.net_conn() {
        record_recipients(&mut conn, user, recipients)?;
    }
    Ok(Filed {
        thread_id: a.thread_id,
        message_id: a.message_id,
        blob_ref,
    })
}

/// File `body`, which `user` submitted over SMTP AUTH, as their sent copy,
/// as [`file()`] does for a web send. `None` when they already hold a
/// message with its Message-ID: the client filed its own copy by IMAP
/// APPEND first, or the submission is a retry. One copy, as Gmail keeps.
/// A copy filed here is marked (`families::submitted`) so that the
/// client's own, which can hold what it did not submit, replaces it.
pub fn file_submitted<S: SentStore + ?Sized>(
    core: &S,
    user: &str,
    body: &[u8],
    recipients: &[String],
) -> io::Result<Option<Filed>> {
    let message_id = crate::headers::message_id_of(body);
    if !message_id.is_empty() && core.thread_for_message_id(user, &message_id).is_some() {
        return Ok(None);
    }
    let filed = file(core, user, body, recipients)?;
    // the client's own copy, if it files one, replaces this one
    let marked = core.net_conn().map(|mut c| {
        mailrs_core_sidestate::families::submitted::mark(&mut c, user, &filed.message_id)
    });
    if let Some(Err(e)) = marked {
        tracing::warn!(%user, error = %e, "submission: a copy the client files will not replace this one");
    }
    Ok(Some(filed))
}

/// `body` without any `Authentication-Results:` naming this server
/// (RFC 8601 §5). Only the receiver writes one; on every other way into a
/// mailbox the header came from whoever wrote the message.
pub(crate) fn without_forged_results<'a, S: SentStore + ?Sized>(
    core: &S,
    body: &'a [u8],
) -> std::borrow::Cow<'a, [u8]> {
    mailrs_rfc5322::auth_results::without_claiming(body, core.authserv_id())
}

/// Remember who the user wrote to, for address autocomplete. Mock
/// addresses are not people and are left out.
pub fn record_recipients(
    conn: &mut Connection,
    user: &str,
    recipients: &[String],
) -> io::Result<()> {
    use mailrs_core_sidestate::families::contact_cards::{autocomplete_key, autocomplete_ts_key};
    let key = autocomplete_key(user);
    let ts_key = autocomplete_ts_key(user);
    let now = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_secs())
        .unwrap_or(0) as f64;
    for raw in recipients {
        let shown = raw.trim();
        let addr = addr_spec(shown);
        if addr.is_empty() || mailrs_core_sidestate::families::mock::is_mock(addr) {
            continue;
        }
        conn.hset(key.as_bytes(), &[(addr.as_bytes(), shown.as_bytes())])
            .map_err(io::Error::other)?;
        conn.zadd(ts_key.as_bytes(), &[(now, addr.as_bytes())])
            .map_err(io::Error::other)?;
    }
    let size = conn.zcard(ts_key.as_bytes()).map_err(io::Error::other)?;
    if size <= CONTACTS_CAP {
        return Ok(());
    }
    let oldest = conn
        .zrange(ts_key.as_bytes(), 0, (size - CONTACTS_CAP) as i64 - 1)
        .map_err(io::Error::other)?;
    let refs: Vec<&[u8]> = oldest.iter().map(Vec::as_slice).collect();
    conn.hdel(key.as_bytes(), &refs).map_err(io::Error::other)?;
    conn.zrem(ts_key.as_bytes(), &refs)
        .map_err(io::Error::other)?;
    Ok(())
}

/// `user@host` out of `Name <user@host>`, or the token itself.
fn addr_spec(raw: &str) -> &str {
    match (raw.rfind('<'), raw.rfind('>')) {
        (Some(start), Some(end)) if end > start => raw[start + 1..end].trim(),
        _ => raw,
    }
}

#[cfg(test)]
#[path = "sent_tests.rs"]
mod tests;
