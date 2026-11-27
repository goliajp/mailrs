//! A self-signed certificate on both ends, a line client that can switch
//! to TLS mid-session, and an in-memory directory holding one account.

use std::sync::{Arc, Mutex};

use tokio::io::{AsyncBufReadExt, AsyncRead, AsyncWrite, AsyncWriteExt, BufReader};
use tokio::net::{TcpListener, TcpStream};
use tokio_rustls::client::TlsStream;

pub(crate) use crate::test_tls::{Cert, cert};

use crate::backend::{
    Account, Directory, Error, Expunged, Filed, FiledCopy, Flag, LabelFolder, Message, Protocol,
    Quota, Result, Selected, ShownMessage, Trashed, Watch,
};

pub(crate) const USER: &str = "alice@golia.example.test";
pub(crate) const PASSWORD: &str = "correct horse";

/// An INBOX in memory: `(uid, flags, bytes, internal_date)`.
type Inbox = Arc<Mutex<Vec<(u32, Vec<Flag>, Vec<u8>, i64)>>>;

/// Uids whose conversation is in the Trash (each message its own
/// conversation here), and a clock that ticks once per move there.
type Trash = Arc<Mutex<(Vec<u32>, i64)>>;

/// Uids whose conversation is held for review as suspected fraud.
type Held = Arc<Mutex<Vec<u32>>>;

/// Labels: `(id, name, uids)`, each message its own conversation.
type Labels = Arc<Mutex<Vec<(String, String, Vec<u32>)>>>;

/// One account and its INBOX.
#[derive(Default)]
pub(crate) struct Memory {
    inbox: Inbox,
    script: Arc<Mutex<Option<String>>>,
    trash: Trash,
    held: Held,
    archived: Held,
    labels: Labels,
    unsubscribed: Arc<Mutex<std::collections::HashSet<String>>>,
}

pub(crate) fn directory() -> Arc<Memory> {
    Arc::new(Memory::default())
}

impl Memory {
    pub(crate) fn add_label(&self, id: &str, name: &str) {
        let mut labels = self.labels.lock().unwrap();
        labels.push((id.to_string(), name.to_string(), Vec::new()));
    }

    /// Hold the conversation of `uid`, as a fraud verdict does.
    pub(crate) fn hold(&self, uid: u32) {
        self.held.lock().unwrap().push(uid);
    }

    /// Archive the conversation of `uid`, as the web does.
    pub(crate) fn archive(&self, uid: u32) {
        self.archived.lock().unwrap().push(uid);
    }

    pub(crate) fn deliver(&self, raw: &str) {
        file(&self.inbox, raw.as_bytes().to_vec(), Vec::new(), 0);
    }
}

fn file(inbox: &Inbox, bytes: Vec<u8>, flags: Vec<Flag>, internal_date: i64) -> Filed {
    let mut inbox = inbox.lock().unwrap();
    let uid = inbox.last().map_or(0, |m| m.0) + 1;
    inbox.push((uid, flags, bytes, internal_date));
    Filed {
        uidvalidity: 7,
        uid,
    }
}

impl Directory for Memory {
    type Account = MemoryAccount;

    fn hostname(&self) -> String {
        "mail.example.test".into()
    }

    async fn login(
        &self,
        user: &str,
        password: &str,
        protocol: Protocol,
    ) -> Result<Option<MemoryAccount>> {
        match password == PASSWORD {
            true => self.open(user, protocol).await,
            false => Ok(None),
        }
    }

    async fn open(&self, user: &str, _: Protocol) -> Result<Option<MemoryAccount>> {
        Ok((user == USER).then(|| MemoryAccount {
            inbox: self.inbox.clone(),
            script: self.script.clone(),
            trash: self.trash.clone(),
            held: self.held.clone(),
            archived: self.archived.clone(),
            labels: self.labels.clone(),
            unsubscribed: self.unsubscribed.clone(),
        }))
    }
}

/// The name the in-memory server goes by in `Authentication-Results:`.
pub(crate) const AUTHSERV: &str = "mx.memory.test";

pub(crate) struct MemoryAccount {
    inbox: Inbox,
    script: Arc<Mutex<Option<String>>>,
    trash: Trash,
    held: Held,
    archived: Held,
    labels: Labels,
    unsubscribed: Arc<Mutex<std::collections::HashSet<String>>>,
}

pub(crate) struct Never;

impl Watch for Never {
    async fn changed(&mut self) {
        std::future::pending::<()>().await
    }
}

impl MemoryAccount {
    fn listing(&self) -> Vec<Message<u32>> {
        let inbox = self.inbox.lock().unwrap();
        (1u32..)
            .zip(inbox.iter())
            .map(|(seqno, (uid, flags, bytes, internal_date))| Message {
                uid: *uid,
                seqno,
                flags: flags.clone(),
                internal_date: *internal_date,
                size: bytes.len() as u64,
                modseq: 1,
                key: *uid,
            })
            .collect()
    }

    /// The listing, less the Trash and held mail, as `ShownMessage`s.
    fn shown_where(&self, keep: impl Fn(u32) -> bool) -> Vec<ShownMessage<(), u32>> {
        let trashed = self.trash.lock().unwrap().0.clone();
        let held = self.held.lock().unwrap().clone();
        self.listing()
            .into_iter()
            .filter(|m| !trashed.contains(&m.uid) && !held.contains(&m.uid) && keep(m.uid))
            .map(|m| ShownMessage {
                mailbox: (),
                uid: m.uid,
                message: m,
            })
            .collect()
    }

    fn drop_uid(&self, uid: u32) {
        self.inbox.lock().unwrap().retain(|m| m.0 != uid);
    }
}

impl Account for MemoryAccount {
    type Mailbox = ();
    type Key = u32;
    type Watch = Never;

    fn user(&self) -> &str {
        USER
    }

    async fn create_folder(&self, _: &str) -> Result<bool> {
        Err(Error::Refused("[CANNOT] fixture has only INBOX".into()))
    }

    async fn unsubscribed(&self) -> Result<Vec<String>> {
        Ok(self.unsubscribed.lock().unwrap().iter().cloned().collect())
    }

    async fn set_subscribed(&self, name: &str, subscribed: bool) -> Result<()> {
        let mut hidden = self.unsubscribed.lock().unwrap();
        if subscribed {
            hidden.remove(name);
        } else {
            hidden.insert(name.to_owned());
        }
        Ok(())
    }

    async fn mailbox_names(&self) -> Result<Vec<String>> {
        Ok(vec!["INBOX".into()])
    }

    async fn mailbox(&self, name: &str) -> Result<Option<()>> {
        Ok(name.eq_ignore_ascii_case("INBOX").then_some(()))
    }

    fn mailbox_name<'a>(&self, _: &'a ()) -> &'a str {
        "INBOX"
    }

    async fn select(&self, _: &()) -> Result<Selected<u32>> {
        let messages = self.listing();
        Ok(Selected {
            uidvalidity: 7,
            uidnext: messages.last().map_or(1, |m| m.uid + 1),
            highest_modseq: 1,
            recent: messages.len() as u32,
            messages,
        })
    }

    async fn messages(&self, _: &()) -> Result<Vec<Message<u32>>> {
        Ok(self.listing())
    }

    async fn read(&self, m: &Message<u32>) -> Result<Option<Vec<u8>>> {
        let inbox = self.inbox.lock().unwrap();
        Ok(inbox.iter().find(|x| x.0 == m.key).map(|x| x.2.clone()))
    }

    async fn store_flags(&self, _: &(), m: &Message<u32>, flags: &[Flag]) -> Result<()> {
        let mut inbox = self.inbox.lock().unwrap();
        let row = inbox.iter_mut().find(|x| x.0 == m.key);
        row.ok_or_else(|| Error::Store("gone".into()))?.1 = flags.to_vec();
        Ok(())
    }

    async fn copy(&self, _: &(), m: &Message<u32>, _: &()) -> Result<Filed> {
        let bytes = self.read(m).await?.unwrap_or_default();
        Ok(file(&self.inbox, bytes, m.flags.clone(), m.internal_date))
    }

    async fn move_to(&self, _: &(), m: &Message<u32>, _: &()) -> Result<Filed> {
        let uid = m.uid;
        Ok(Filed {
            uidvalidity: 7,
            uid,
        })
    }

    async fn expunge(&self, _: &(), doomed: &[Message<u32>]) -> Expunged {
        for m in doomed {
            self.drop_uid(m.uid);
        }
        Expunged {
            removed: doomed.iter().map(|m| m.uid).collect(),
            failed: None,
        }
    }

    fn unique_id(&self, m: &Message<u32>) -> String {
        format!("u{}", m.uid)
    }

    fn authserv_id(&self) -> Option<&str> {
        Some(AUTHSERV)
    }

    async fn remove(&self, _: &(), m: &Message<u32>) -> Result<()> {
        self.drop_uid(m.uid);
        Ok(())
    }

    async fn filed_copy(&self, _: &(), _: &[u8]) -> Result<Option<FiledCopy>> {
        Ok(None)
    }

    async fn replace_submitted(
        &self,
        _: &(),
        _: Filed,
        _: Vec<u8>,
        _: Vec<Flag>,
        _: Option<i64>,
    ) -> Result<Filed> {
        Err(Error::Refused(
            "nothing here is filed for a submission".into(),
        ))
    }

    async fn append(
        &self,
        _: &(),
        bytes: Vec<u8>,
        flags: Vec<Flag>,
        internal_date: Option<i64>,
    ) -> Result<Filed> {
        Ok(file(&self.inbox, bytes, flags, internal_date.unwrap_or(0)))
    }

    async fn vanished_since(&self, _: &(), _: u64) -> Result<Vec<u32>> {
        Ok(Vec::new())
    }

    async fn quota(&self) -> Result<Quota> {
        Ok(Quota { used: 0, limit: 0 })
    }

    fn watch(&self, _: &()) -> Never {
        Never
    }

    async fn sieve_script(&self) -> Result<Option<String>> {
        Ok(self.script.lock().unwrap().clone())
    }

    async fn put_sieve_script(&self, body: &str) -> Result<()> {
        *self.script.lock().unwrap() = Some(body.to_string());
        Ok(())
    }

    async fn delete_sieve_script(&self) -> Result<()> {
        *self.script.lock().unwrap() = None;
        Ok(())
    }

    async fn trashed(&self) -> Result<Trashed<(), u32>> {
        let (uids, latest) = self.trash.lock().unwrap().clone();
        let messages = self
            .listing()
            .into_iter()
            .filter(|m| uids.contains(&m.uid))
            .map(|m| ShownMessage {
                mailbox: (),
                uid: m.uid,
                message: m,
            })
            .collect();
        Ok(Trashed { messages, latest })
    }

    async fn held(&self) -> Result<Trashed<(), u32>> {
        let uids = self.held.lock().unwrap().clone();
        let messages = self
            .listing()
            .into_iter()
            .filter(|m| uids.contains(&m.uid))
            .map(|m| ShownMessage {
                mailbox: (),
                uid: m.uid,
                message: m,
            })
            .collect();
        Ok(Trashed {
            messages,
            latest: 0,
        })
    }

    async fn labels(&self) -> Result<Vec<LabelFolder<(), u32>>> {
        let labels = self.labels.lock().unwrap().clone();
        let trashed = self.trash.lock().unwrap().0.clone();
        let listing = self.listing();
        Ok(labels
            .into_iter()
            .map(|(id, name, uids)| LabelFolder {
                id,
                name,
                messages: listing
                    .iter()
                    .filter(|m| uids.contains(&m.uid) && !trashed.contains(&m.uid))
                    .map(|m| ShownMessage {
                        mailbox: (),
                        uid: m.uid,
                        message: m.clone(),
                    })
                    .collect(),
            })
            .collect())
    }

    async fn set_label(&self, _: &(), m: &Message<u32>, id: &str, on: bool) -> Result<bool> {
        let mut labels = self.labels.lock().unwrap();
        let label = labels.iter_mut().find(|l| l.0 == id);
        let label = label.ok_or_else(|| Error::Store("no such label".into()))?;
        label.2.retain(|u| *u != m.uid);
        if on {
            label.2.push(m.uid);
        }
        Ok(true)
    }

    async fn archived(&self) -> Result<Trashed<(), u32>> {
        let archived = self.archived.lock().unwrap().clone();
        Ok(Trashed {
            messages: self.shown_where(|uid| archived.contains(&uid)),
            latest: 0,
        })
    }

    async fn all_mail(&self) -> Result<Trashed<(), u32>> {
        Ok(Trashed {
            messages: self.shown_where(|_| true),
            latest: 0,
        })
    }

    async fn set_archived(&self, _: &(), m: &Message<u32>, archived: bool) -> Result<bool> {
        let mut set = self.archived.lock().unwrap();
        set.retain(|u| *u != m.uid);
        if archived {
            set.push(m.uid);
        }
        Ok(true)
    }

    async fn set_trashed(&self, _: &(), m: &Message<u32>, trashed: bool) -> Result<bool> {
        let mut trash = self.trash.lock().unwrap();
        trash.0.retain(|u| *u != m.uid);
        if trashed {
            trash.0.push(m.uid);
            trash.1 += 1;
        }
        Ok(true)
    }
}

pub(crate) async fn listener() -> (TcpListener, std::net::SocketAddr) {
    let l = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let addr = l.local_addr().unwrap();
    (l, addr)
}

pub(crate) struct Client<S> {
    io: BufReader<S>,
}

impl Client<TcpStream> {
    pub(crate) async fn connect(addr: std::net::SocketAddr) -> Self {
        Self {
            io: BufReader::new(TcpStream::connect(addr).await.unwrap()),
        }
    }

    /// The handshake, on whatever the server has not answered yet.
    pub(crate) async fn upgrade(self, cert: &Cert) -> Client<TlsStream<TcpStream>> {
        assert!(self.io.buffer().is_empty(), "server spoke before TLS");
        let name = rustls::pki_types::ServerName::try_from("localhost").unwrap();
        let tls = cert
            .connector
            .connect(name, self.io.into_inner())
            .await
            .unwrap();
        Client {
            io: BufReader::new(tls),
        }
    }
}

impl Client<TlsStream<TcpStream>> {
    pub(crate) async fn connect_tls(addr: std::net::SocketAddr, cert: &Cert) -> Self {
        Client::connect(addr).await.upgrade(cert).await
    }
}

impl<S: AsyncRead + AsyncWrite + Unpin> Client<S> {
    pub(crate) async fn send(&mut self, raw: &str) {
        self.io.get_mut().write_all(raw.as_bytes()).await.unwrap();
        self.io.get_mut().flush().await.unwrap();
    }

    pub(crate) async fn line(&mut self) -> String {
        let mut l = String::new();
        self.io.read_line(&mut l).await.unwrap();
        assert!(!l.is_empty(), "connection closed");
        l
    }

    /// Whether the server closed the connection without sending more.
    pub(crate) async fn eof(&mut self) -> bool {
        let mut l = String::new();
        self.io.read_line(&mut l).await.is_ok_and(|n| n == 0)
    }

    /// Lines up to and including the first one starting with `end`.
    pub(crate) async fn until(&mut self, end: &str) -> String {
        let mut out = String::new();
        loop {
            let l = self.line().await;
            out.push_str(&l);
            if l.starts_with(end) {
                return out;
            }
        }
    }
}
