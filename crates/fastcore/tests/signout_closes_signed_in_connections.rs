//! Ending an account's sign-ins closes the connections it already has open:
//! an IMAP client in IDLE, a POP3 session, and an SMTP submission session on
//! a real receiver, each told why. Another account's connection stays. The
//! sign-out travels the real channel to the real listeners, as webapi sends
//! it when a password is cleared.
//!
//! A sign-out published while a listener is not subscribed reaches nobody,
//! so each (re)subscription looks over the connections held and closes
//! those of accounts cleared meanwhile. A listener's first subscription
//! takes that same path, which is how a missed sign-out is played here.
//!
//! One test, because the receiver reads its configuration from the
//! environment once per process.

use std::sync::Arc;
use std::time::Duration;

use base64::Engine;
use mailrs_core_api::method::admin::AddAccountRequest;
use mailrs_core_sidestate::keys::signout;
use mailrs_mail_protocols::Guarded;
use tokio::io::{AsyncBufReadExt, AsyncWriteExt, BufReader, DuplexStream};
use tokio::net::TcpStream;

const KEVY: &str = "mem://signout-closes-signed-in-connections";
const SECRET: &str = "secret";
const ALICE: &str = "alice@golia.example";
const BOB: &str = "bob@golia.example";
/// Cleared while fastcore's listener was not subscribed.
const CAROL: &str = "carol@golia.example";
/// Cleared while the receiver missed the sign-out.
const DAVE: &str = "dave@golia.example";
const PW: &str = "a-real-password-1";

struct Conn<R> {
    reader: BufReader<R>,
}

impl<R: tokio::io::AsyncRead + Unpin> Conn<R> {
    async fn line(&mut self) -> String {
        let mut line = String::new();
        match tokio::time::timeout(Duration::from_secs(5), self.reader.read_line(&mut line)).await {
            Ok(Ok(0)) => "<closed>".into(),
            Ok(Ok(_)) => line.trim_end().to_string(),
            Ok(Err(e)) => format!("<error {e}>"),
            Err(_) => "<nothing within 5s>".into(),
        }
    }
}

type Side = (
    Conn<tokio::io::ReadHalf<DuplexStream>>,
    tokio::io::WriteHalf<DuplexStream>,
);

fn split(client: DuplexStream) -> Side {
    let (r, w) = tokio::io::split(client);
    (
        Conn {
            reader: BufReader::new(r),
        },
        w,
    )
}

async fn imap_signed_in<D>(dir: &Arc<D>, user: &str, password: &str) -> Side
where
    D: mailrs_mail_protocols::backend::Directory,
{
    let (client, server) = tokio::io::duplex(1 << 16);
    tokio::spawn(mailrs_mail_protocols::imap::run(dir.clone(), server));
    let (mut r, mut w) = split(client);
    r.line().await;
    w.write_all(format!("a1 LOGIN {user} \"{password}\"\r\n").as_bytes())
        .await
        .unwrap();
    assert_eq!(r.line().await, "a1 OK LOGIN completed");
    (r, w)
}

async fn pop_signed_in<D: mailrs_mail_protocols::backend::Directory>(
    guarded: &Arc<D>,
    user: &str,
    password: &str,
) -> Side {
    let (client, server) = tokio::io::duplex(1 << 16);
    tokio::spawn(mailrs_mail_protocols::pop3::session(
        guarded.clone(),
        server,
        None,
    ));
    let (mut pop, mut pop_w) = split(client);
    pop.line().await;
    pop_w
        .write_all(format!("USER {user}\r\nPASS {password}\r\n").as_bytes())
        .await
        .unwrap();
    assert_eq!(pop.line().await, "+OK send PASS");
    let reply = pop.line().await;
    assert!(reply.starts_with("+OK"), "pop3 sign-in: {reply}");

    (pop, pop_w)
}

async fn sieve_signed_in<D: mailrs_mail_protocols::backend::Directory>(
    guarded: &Arc<D>,
    user: &str,
    password: &str,
) -> Side {
    let (client, server) = tokio::io::duplex(1 << 16);
    tokio::spawn(mailrs_mail_protocols::managesieve::session(
        guarded.clone(),
        server,
        None,
    ));
    let (mut reader, mut writer) = split(client);
    loop {
        let line = reader.line().await;
        if line == "OK" {
            break;
        }
        assert!(
            line.starts_with('"'),
            "unexpected ManageSieve greeting: {line}"
        );
    }
    let plain = base64::engine::general_purpose::STANDARD.encode(format!("\0{user}\0{password}"));
    writer
        .write_all(format!("AUTHENTICATE \"PLAIN\" \"{plain}\"\r\n").as_bytes())
        .await
        .unwrap();
    assert!(reader.line().await.starts_with("OK"));
    (reader, writer)
}

type Smtp = (
    Conn<tokio::net::tcp::OwnedReadHalf>,
    tokio::net::tcp::OwnedWriteHalf,
);

async fn smtp_signed_in(port: u16, user: &str, password: &str) -> Smtp {
    let (r, mut w) = TcpStream::connect(("127.0.0.1", port))
        .await
        .unwrap()
        .into_split();
    let mut r = Conn {
        reader: BufReader::new(r),
    };
    r.line().await;
    w.write_all(b"EHLO sender.example.org\r\n").await.unwrap();
    while !r.line().await.starts_with("250 ") {}
    let plain = base64::engine::general_purpose::STANDARD.encode(format!("\0{user}\0{password}"));
    w.write_all(format!("AUTH PLAIN {plain}\r\n").as_bytes())
        .await
        .unwrap();
    assert!(r.line().await.starts_with("235"), "smtp sign-in as {user}");
    (r, w)
}

/// Publish the sign-out once every listener has subscribed.
fn sign_out(address: &str, listeners: usize) {
    let mut c = kevy_client::Connection::connect(KEVY).unwrap();
    for _ in 0..200 {
        // the publish that every listener hears is the one that counts
        if c.publish(signout::CHANNEL, b"probe@nowhere.example")
            .unwrap()
            >= listeners
        {
            break;
        }
        std::thread::sleep(Duration::from_millis(20));
    }
    signout::publish(&mut c, address).unwrap();
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn ending_an_accounts_sign_ins_closes_its_open_connections() {
    let tmp = tempfile::tempdir().unwrap();
    let maildir = tmp.path().join("maildir");
    std::fs::create_dir(&maildir).unwrap();
    let mailbox = mailrs_mailbox_kevy::KevyMailboxStore::new(Arc::new(
        kevy_embedded::Store::open(kevy_embedded::Config::default()).unwrap(),
    ));
    let mut state = mailrs_fastcore::FastcoreState::new(mailbox);
    state.net_url = Some(KEVY.into());
    let state = Arc::new(state);
    let router = mailrs_fastcore::build_router_with_secret(state.clone(), SECRET.into());
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let core = format!("http://{}", listener.local_addr().unwrap());
    tokio::spawn(async move { axum::serve(listener, router).await });
    let client = mailrs_core_api::client::Client::new(core.clone(), SECRET);
    for address in [ALICE, BOB, CAROL, DAVE] {
        client
            .add_account(&AddAccountRequest {
                address: address.into(),
                display_name: String::new(),
                password: PW.into(),
                password_hash: None,
            })
            .await
            .unwrap();
    }

    let bob_identity = client.login_principal(BOB).await.unwrap().identity.unwrap();

    // SAFETY: the only test in this binary, before anything reads them
    unsafe {
        std::env::set_var("MAILRS_KEVY_URL", KEVY);
        std::env::set_var("MAILRS_CORE_RPC_BASE", &core);
        std::env::set_var("MAILRS_CORE_API_SECRET", SECRET);
        std::env::set_var("MAILRS_SPOOL_ROOT", tmp.path().join("spool"));
        std::env::set_var("MAILRS_MAILDIR", &maildir);
        std::env::set_var("MAILRS_LOCAL_DOMAINS", "golia.example");
        std::env::set_var("MAILRS_ANTISPAM_ENABLED", "false");
        std::env::set_var("MAILRS_PORT", "0");
        std::env::set_var("MAILRS_SUBMISSION_PORT", "0");
        std::env::set_var("MAILRS_SMTPS_PORT", "0");
        std::env::set_var("MAILRS_HOSTNAME", "mx.example.test");
    }
    let _kevy = kevy_client::Connection::connect(KEVY).unwrap();

    // fastcore's protocols, wired as `protocols::spawn` wires them, the
    // listener left for later
    let dir = mailrs_fastcore::FastcoreDirectory::new(state, maildir);
    let guard = mailrs_auth_guard::kevy::guard_for(Some(KEVY));
    let guarded = Arc::new(Guarded::new(Arc::new(dir), guard));
    let receiver = mailrs_receiver::start().await;

    // carol and dave are cleared with nobody told: no sign-out is published
    let (mut carol, mut carol_w) = imap_signed_in(&guarded, CAROL, PW).await;
    carol_w.write_all(b"c1 IDLE\r\n").await.unwrap();
    assert_eq!(carol.line().await, "+ idling");
    let (mut dave, _dave_w) = smtp_signed_in(receiver.submission.port(), DAVE, PW).await;
    let cleared = mailrs_core_api::method::admin::ClearPasswordRequest {
        by: "root@golia.example".into(),
    };
    for address in [CAROL, DAVE] {
        client
            .clear_account_password(address, &cleared)
            .await
            .unwrap();
    }
    mailrs_fastcore::listen_for_signouts(KEVY.to_string(), guarded.clone());
    assert_eq!(
        carol.line().await,
        "* BYE [ALERT] Signed out: an administrator ended this account's sign-ins",
        "the subscription did not close an account cleared while it was down"
    );
    receiver.end_cleared().await;
    let r = dave.line().await;
    assert!(
        r.starts_with("421"),
        "receiver after a missed sign-out: {r}"
    );

    // Both devices use the same mailbox and source address. Only the
    // connections whose credential was deleted should receive a sign-out.
    let mut registry = kevy_client::Connection::connect(KEVY).unwrap();
    let owner = Some(bob_identity.credential_owner());
    let issue = |db: &mut kevy_client::Connection, name| {
        mailrs_auth_guard::app_passwords::create_for(db, BOB, name, 1, owner.clone())
            .unwrap()
            .unwrap()
    };
    let (lost_id, lost) = issue(&mut registry, "lost");
    let (_, retained) = issue(&mut registry, "retained");
    let (mut lost_imap, _iw) = imap_signed_in(&guarded, BOB, &lost).await;
    let (mut lost_smtp, _sw) = smtp_signed_in(receiver.submission.port(), BOB, &lost).await;
    let (mut lost_pop, _pw) = pop_signed_in(&guarded, BOB, &lost).await;
    let (mut lost_sieve, _vw) = sieve_signed_in(&guarded, BOB, &lost).await;
    let (mut retained_imap, mut rw) = imap_signed_in(&guarded, BOB, &retained).await;
    assert!(mailrs_auth_guard::app_passwords::revoke(&mut registry, BOB, &lost_id).unwrap());
    assert_eq!(
        lost_imap.line().await,
        "* BYE [ALERT] Signed out: this device credential is no longer available"
    );
    assert!(lost_smtp.line().await.starts_with("421"));
    assert!(lost_pop.line().await.starts_with("-ERR Signed out"));
    assert!(lost_sieve.line().await.starts_with("BYE"));
    rw.write_all(b"k2 NOOP\r\n").await.unwrap();
    assert_eq!(retained_imap.line().await, "k2 OK NOOP completed");

    let (mut idle, mut idle_w) = imap_signed_in(&guarded, ALICE, PW).await;
    idle_w.write_all(b"a2 IDLE\r\n").await.unwrap();
    assert_eq!(idle.line().await, "+ idling");
    let (mut other, mut other_w) = imap_signed_in(&guarded, BOB, PW).await;

    let (mut pop, _pw) = pop_signed_in(&guarded, ALICE, PW).await;
    let (mut smtp_r, _smtp_w) = smtp_signed_in(receiver.submission.port(), ALICE, PW).await;

    tokio::task::spawn_blocking(|| sign_out(ALICE, 2))
        .await
        .unwrap();

    assert_eq!(
        idle.line().await,
        "* BYE [ALERT] Signed out: an administrator ended this account's sign-ins"
    );
    assert_eq!(idle.line().await, "<closed>", "imap stayed open after BYE");
    assert_eq!(
        pop.line().await,
        "-ERR Signed out: an administrator ended this account's sign-ins"
    );
    let r = smtp_r.line().await;
    assert!(r.starts_with("421"), "smtp: {r}");

    other_w.write_all(b"a3 NOOP\r\n").await.unwrap();
    assert_eq!(
        other.line().await,
        "a3 OK NOOP completed",
        "another account was signed out"
    );
    // A listener that missed a revocation must still close an active reader
    // on reconnect, even when the account password and identity remain valid.
    use mailrs_core_sidestate::families::mailbox_overrides::{self, Entry, Overrides};
    mailbox_overrides::replace(
        &mut kevy_client::Connection::connect(KEVY).unwrap(),
        bob_identity,
        &Overrides {
            overrides: vec![Entry {
                permission: "mail.read".into(),
                granted: false,
            }],
        },
    )
    .unwrap();
    mailrs_mail_protocols::end_cleared(&guarded).await;
    assert!(other.line().await.starts_with("* BYE"));
    let (client, server) = tokio::io::duplex(8192);
    tokio::spawn(mailrs_mail_protocols::pop3::session(
        guarded.clone(),
        server,
        None,
    ));
    let (mut denied, mut writer) = split(client);
    denied.line().await;
    writer
        .write_all(format!("USER {BOB}\r\nPASS {PW}\r\n").as_bytes())
        .await
        .unwrap();
    assert_eq!(denied.line().await, "+OK send PASS");
    assert!(denied.line().await.starts_with("-ERR"));
}
