//! Every IMAP, POP3 and ManageSieve sign-in goes through the shared login
//! guard: a locked attempt is refused before the password is looked at.

use std::cell::Cell;
use std::net::{IpAddr, Ipv4Addr};
use std::sync::Arc;

use mailrs_auth_guard::events::{Channel, Credential, LoginEvent, Outcome};
use mailrs_auth_guard::login::{LoginGuard, ProtocolCheck, Verdict};

use mailrs_auth_guard::signins::Device;

use crate::backend::{Directory, Error, Protocol, Result};

tokio::task_local! {
    /// The client of the connection this task serves; set by the accept
    /// loop for the life of the connection.
    static PEER: IpAddr;
    static AUTH_DEVICE: Cell<Option<(Device, Arc<dyn LoginGuard>)>>;
}

/// Run `f` as the task serving a connection from `peer`.
pub(crate) async fn serving<F: std::future::Future>(peer: IpAddr, f: F) -> F::Output {
    PEER.scope(peer.to_canonical(), f).await
}

/// Isolate the authenticated device even when a protocol session is driven
/// directly or starts afresh after negotiating TLS.
pub(crate) async fn device_session<F: std::future::Future>(f: F) -> F::Output {
    AUTH_DEVICE.scope(Cell::new(None), f).await
}

/// The client of the current connection; unspecified outside one (a
/// session driven directly, as tests do).
pub fn peer() -> IpAddr {
    PEER.try_with(|p| *p)
        .unwrap_or(IpAddr::V4(Ipv4Addr::UNSPECIFIED))
}

/// A [`Directory`] whose sign-ins the login guard counts and can refuse.
pub struct Guarded<D> {
    dir: Arc<D>,
    guard: Arc<dyn LoginGuard>,
    signins: mailrs_auth_guard::signins::Signins,
}

impl<D> Guarded<D> {
    pub fn new(dir: Arc<D>, guard: Arc<dyn LoginGuard>) -> Self {
        let _ = DENIED.set(guard.clone());
        Self {
            dir,
            guard,
            signins: mailrs_auth_guard::signins::Signins::default(),
        }
    }

    pub fn start_device_checks(&self) {
        self.signins.start_device_checks(self.guard.clone());
    }

    /// Reconcile the affected account when a device grant changes.
    pub async fn check_devices(&self, account: &str) {
        self.signins
            .check_devices(account, self.guard.as_ref())
            .await;
    }

    /// The connections signed in through this directory, for whoever ends
    /// an account's sign-ins.
    pub fn signed_in(&self) -> mailrs_auth_guard::signins::Signins {
        self.signins.clone()
    }
}

/// Where connections an allowlist turns away are recorded: the accept
/// loops run before any session, so they reach the process's guard here.
static DENIED: std::sync::OnceLock<Arc<dyn LoginGuard>> = std::sync::OnceLock::new();

/// Record a connection from `peer` that `listener`'s allowlist refused.
pub(crate) async fn denied(peer: IpAddr, listener: &'static str) {
    let channel = match listener {
        "pop3" | "pop3s" => Channel::Pop3,
        "managesieve" => Channel::Managesieve,
        _ => Channel::Imap,
    };
    let event = LoginEvent::new(
        channel,
        Credential::Password,
        peer,
        "",
        Outcome::DeniedByAllowlist,
    );
    match DENIED.get() {
        Some(guard) => guard.record(event).await,
        None => event.log(),
    }
}

fn channel(protocol: Protocol) -> Channel {
    match protocol {
        Protocol::Imap => Channel::Imap,
        Protocol::Pop3 => Channel::Pop3,
        Protocol::ManageSieve => Channel::Managesieve,
    }
}

fn locked_text(protocol: Protocol, verdict: Verdict) -> String {
    let minutes = verdict.retry_after_minutes();
    let text = format!("Too many failed sign-in attempts, try again in {minutes} minutes");
    temporary_refusal(protocol, &text)
}

fn temporary_refusal(protocol: Protocol, text: &str) -> String {
    match protocol {
        Protocol::Imap => format!("[UNAVAILABLE] {text}"),
        Protocol::Pop3 => format!("[SYS/TEMP] {text}"),
        Protocol::ManageSieve => format!("(TRYLATER) {text}"),
    }
}

fn app_only_text(protocol: Protocol) -> String {
    let text = mailrs_auth_guard::password::app_only_notice();
    match protocol {
        Protocol::Imap => format!("[AUTHENTICATIONFAILED] {text}"),
        _ => text,
    }
}

fn cleared_text(protocol: Protocol) -> String {
    let text = mailrs_auth_guard::password::cleared_notice();
    match protocol {
        Protocol::Imap => format!("[EXPIRED] {text}"),
        Protocol::Pop3 => format!("[AUTH] {text}"),
        Protocol::ManageSieve => text,
    }
}

impl<D: Directory> Directory for Guarded<D> {
    type Account = D::Account;

    fn hostname(&self) -> String {
        self.dir.hostname()
    }

    async fn login(
        &self,
        user: &str,
        password: &str,
        protocol: Protocol,
    ) -> Result<Option<Self::Account>> {
        let _ = AUTH_DEVICE.try_with(|slot| slot.set(None));
        let source = peer();
        let event = |credential, result| {
            LoginEvent::new(channel(protocol), credential, source, user, result)
        };
        let (verdict, account_lock) = self.guard.password_gate(source, user).await;
        if verdict == Verdict::Unavailable {
            return Err(Error::Refused(temporary_refusal(
                protocol,
                "Sign-in temporarily unavailable",
            )));
        }
        if let Verdict::Locked { .. } = verdict {
            self.guard
                .record(event(Credential::Password, Outcome::Locked))
                .await;
            return Err(Error::Refused(locked_text(protocol, verdict)));
        }
        match self.guard.protocol_password(user, password).await {
            ProtocolCheck::AppPassword(id, owner) => {
                let opened = self
                    .dir
                    .open_for_device(user, protocol, owner.clone())
                    .await;
                let outcome = match &opened {
                    Ok(Some(_)) => {
                        let device = Device {
                            id: id.clone(),
                            owner,
                        };
                        let _ = AUTH_DEVICE
                            .try_with(|slot| slot.set(Some((device, self.guard.clone()))));
                        self.guard.app_succeeded(source, user).await;
                        Outcome::Ok
                    }
                    Ok(None) => {
                        self.guard.failed(source, user).await;
                        Outcome::BadPassword
                    }
                    Err(_) => return opened,
                };
                let mut e = event(Credential::AppPassword, outcome);
                e.key_id = Some(id);
                self.guard.record(e).await;
                return opened;
            }
            ProtocolCheck::AppOnly => {
                self.guard.failed(source, user).await;
                self.guard
                    .record(event(Credential::AppPassword, Outcome::BadPassword))
                    .await;
                return Err(Error::Refused(app_only_text(protocol)));
            }
            ProtocolCheck::Unavailable => {
                return Err(Error::Refused(temporary_refusal(
                    protocol,
                    "Sign-in temporarily unavailable",
                )));
            }
            ProtocolCheck::TryAccountPassword if account_lock > 0 => {
                let verdict = Verdict::Locked {
                    retry_after_secs: account_lock,
                };
                self.guard
                    .record(event(Credential::Password, Outcome::Locked))
                    .await;
                return Err(Error::Refused(locked_text(protocol, verdict)));
            }
            ProtocolCheck::TryAccountPassword => {}
        }
        let event = |result| event(Credential::Password, result);
        let signed_in = self.dir.login(user, password, protocol).await;
        match &signed_in {
            Ok(Some(_)) => {
                self.guard.succeeded(source, user).await;
                self.guard.record(event(Outcome::Ok)).await;
            }
            Ok(None) => {
                self.guard.failed(source, user).await;
                self.guard.record(event(Outcome::BadPassword)).await;
                // told why only after a password was tried, and counted as a
                // failure all the same, so this cannot be used to list accounts
                if self.dir.password_cleared(user).await {
                    return Err(Error::Refused(cleared_text(protocol)));
                }
            }
            Err(_) => {}
        }
        signed_in
    }

    fn open(
        &self,
        user: &str,
        protocol: Protocol,
    ) -> impl Future<Output = Result<Option<Self::Account>>> + Send {
        self.dir.open(user, protocol)
    }

    fn open_for_device(
        &self,
        user: &str,
        protocol: Protocol,
        owner: Option<[String; 2]>,
    ) -> impl Future<Output = Result<Option<Self::Account>>> + Send {
        self.dir.open_for_device(user, protocol, owner)
    }

    fn signins(&self) -> Option<&mailrs_auth_guard::signins::Signins> {
        Some(&self.signins)
    }

    fn must_end_session(&self, account: &str) -> impl Future<Output = bool> + Send {
        self.dir.must_end_session(account)
    }

    fn password_cleared(&self, account: &str) -> impl Future<Output = bool> + Send {
        self.dir.password_cleared(account)
    }
}

/// Close the connections of every account signed in here whose password
/// has been cleared: for when the sign-out that would have closed them was
/// published while nobody was listening.
pub async fn end_cleared<D: Directory>(dir: &Guarded<D>) {
    for account in dir.signins.sweep() {
        dir.check_devices(&account).await;
        if dir.dir.must_end_session(&account).await {
            let closed = dir.signins.end(&account);
            tracing::info!(
                account = %mailrs_auth_guard::login::loggable_account(&account),
                closed,
                "closed connections of an account signed out while unheard"
            );
        }
    }
}

/// Register a connection that has signed in as `account`, `None` when the
/// directory keeps no registry. `since` is taken before the command that
/// signed in was handled, so an end or a sweep landing between the
/// credential check and the registration still closes it.
pub(crate) async fn register<D: Directory>(
    dir: &D,
    account: &str,
    since: std::time::Instant,
) -> Option<mailrs_auth_guard::signins::SignedIn> {
    let signins = dir.signins()?;
    let signed_in = match AUTH_DEVICE.try_with(Cell::take).ok().flatten() {
        Some((device, guard)) => {
            signins
                .enter_device(account, device, since, guard.as_ref())
                .await
        }
        None => signins.enter_since(account, since),
    };
    if signed_in.missed_sweep() && dir.must_end_session(account).await {
        signins.end(account);
    }
    Some(signed_in)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn locked_replies_name_the_wait() {
        let v = Verdict::Locked {
            retry_after_secs: 1800,
        };
        assert_eq!(
            locked_text(Protocol::Imap, v),
            "[UNAVAILABLE] Too many failed sign-in attempts, try again in 30 minutes"
        );
        assert_eq!(
            locked_text(Protocol::Pop3, v),
            "[SYS/TEMP] Too many failed sign-in attempts, try again in 30 minutes"
        );
        assert_eq!(
            locked_text(Protocol::ManageSieve, v),
            "(TRYLATER) Too many failed sign-in attempts, try again in 30 minutes"
        );
    }

    /// Five wrong IMAP passwords lock the account for the source on every
    /// protocol: the right password is then refused on IMAP and on POP3.
    #[tokio::test]
    async fn failures_on_one_protocol_lock_all_of_them() {
        use crate::test_support::{Client, PASSWORD, USER, directory, listener};
        let guard: Arc<dyn LoginGuard> =
            Arc::new(mailrs_auth_guard::login::MemoryLoginGuard::default());
        let dir = Arc::new(Guarded::new(directory(), guard.clone()));
        let (imap, imap_addr) = listener().await;
        tokio::spawn(crate::imap::serve_plain(imap, dir.clone(), None));
        let (pop3, pop3_addr) = listener().await;
        tokio::spawn(crate::pop3::serve_plain(pop3, dir, None));

        let mut c = Client::connect(imap_addr).await;
        c.line().await;
        for i in 0..5 {
            c.send(&format!("b{i} LOGIN \"{USER}\" \"wrong\"\r\n"))
                .await;
            let r = c.line().await;
            assert!(
                r.starts_with(&format!("b{i} NO invalid credentials")),
                "{r}"
            );
        }
        let mut c = Client::connect(imap_addr).await;
        c.line().await;
        c.send(&format!("c1 LOGIN \"{USER}\" \"{PASSWORD}\"\r\n"))
            .await;
        let r = c.line().await;
        assert!(
            r.starts_with("c1 NO [UNAVAILABLE] Too many failed sign-in attempts"),
            "{r}"
        );

        let mut p = Client::connect(pop3_addr).await;
        p.line().await;
        p.send(&format!("USER {USER}\r\n")).await;
        p.line().await;
        p.send(&format!("PASS {PASSWORD}\r\n")).await;
        let r = p.line().await;
        assert!(
            r.starts_with("-ERR [SYS/TEMP] Too many failed sign-in attempts"),
            "{r}"
        );
    }

    #[tokio::test]
    async fn the_peer_is_the_connections_client() {
        assert_eq!(peer(), IpAddr::V4(Ipv4Addr::UNSPECIFIED));
        let mapped: IpAddr = "::ffff:192.0.2.7".parse().unwrap();
        let seen = serving(mapped, async { peer() }).await;
        assert_eq!(seen, "192.0.2.7".parse::<IpAddr>().unwrap());
    }

    /// A store that knows one app password, and may hold the account to
    /// app passwords only.
    struct AppGuard {
        inner: mailrs_auth_guard::login::MemoryLoginGuard,
        app_only: bool,
    }

    const APP: &str = "abcdefghijkmnpqr";

    #[async_trait::async_trait]
    impl LoginGuard for AppGuard {
        async fn device_registered(&self, _: &str, id: &str, owner: Option<[String; 2]>) -> bool {
            id == "k1" && owner.is_none()
        }
        async fn protocol_password(&self, _: &str, secret: &str) -> ProtocolCheck {
            if secret == "old-device-secret" {
                return ProtocolCheck::AppPassword(
                    "old-device".into(),
                    Some(["former-user".into(), "former-mailbox".into()]),
                );
            }
            match (secret == APP, self.app_only) {
                (true, _) => ProtocolCheck::AppPassword("k1".into(), None),
                (false, true) => ProtocolCheck::AppOnly,
                (false, false) => ProtocolCheck::TryAccountPassword,
            }
        }
        async fn check(&self, s: IpAddr, a: &str) -> Verdict {
            self.inner.check(s, a).await
        }
        async fn failed(&self, s: IpAddr, a: &str) {
            self.inner.failed(s, a).await
        }
        async fn succeeded(&self, s: IpAddr, a: &str) {
            self.inner.succeeded(s, a).await
        }
        async fn record(&self, e: LoginEvent) {
            self.inner.record(e).await
        }
        async fn events(
            &self,
            q: mailrs_auth_guard::events::Query,
        ) -> std::io::Result<Vec<LoginEvent>> {
            self.inner.events(q).await
        }
        async fn protocol_usage(
            &self,
            d: u64,
        ) -> std::io::Result<Vec<mailrs_auth_guard::protocol_usage::Usage>> {
            self.inner.protocol_usage(d).await
        }
        async fn take_alerts(
            &self,
            m: usize,
        ) -> std::io::Result<Vec<mailrs_auth_guard::alerts::Alert>> {
            self.inner.take_alerts(m).await
        }
        async fn raise(&self, a: mailrs_auth_guard::alerts::Alert) -> std::io::Result<bool> {
            self.inner.raise(a).await
        }
    }

    /// IMAP takes an app password; held to app passwords only, the account
    /// password is refused with where to make one, and each sign-in is
    /// recorded with what was presented.
    #[tokio::test]
    async fn an_app_password_signs_in_and_can_be_the_only_way() {
        use crate::test_support::{Client, PASSWORD, USER, directory, listener};
        for app_only in [false, true] {
            let guard = Arc::new(AppGuard {
                inner: mailrs_auth_guard::login::MemoryLoginGuard::default(),
                app_only,
            });
            let dir = Arc::new(Guarded::new(directory(), guard.clone()));
            let (imap, addr) = listener().await;
            tokio::spawn(crate::imap::serve_plain(imap, dir, None));
            let mut c = Client::connect(addr).await;
            c.line().await;
            c.send(&format!("a1 LOGIN \"{USER}\" \"{APP}\"\r\n")).await;
            let r = c.line().await;
            assert!(
                r.starts_with("a1 OK"),
                "app password, app_only={app_only}: {r}"
            );
            let mut c = Client::connect(addr).await;
            c.line().await;
            c.send(&format!("a2 LOGIN \"{USER}\" \"{PASSWORD}\"\r\n"))
                .await;
            let r = c.line().await;
            match app_only {
                false => assert!(r.starts_with("a2 OK"), "{r}"),
                true => assert!(r.starts_with("a2 NO [AUTHENTICATIONFAILED] This account signs in to mail apps with an app password only"), "{r}"),
            }
            let mut stale = Client::connect(addr).await;
            stale.line().await;
            stale
                .send(&format!("a3 LOGIN {USER} old-device-secret\r\n"))
                .await;
            assert!(stale.line().await.starts_with("a3 NO"));
            let events = guard.events(Default::default()).await.unwrap();
            let creds: Vec<_> = events
                .iter()
                .map(|e| (e.credential, e.result, e.key_id.clone()))
                .collect();
            assert!(creds.contains(&(
                Credential::AppPassword,
                Outcome::BadPassword,
                Some("old-device".into()),
            )));
            assert!(
                creds.contains(&(Credential::AppPassword, Outcome::Ok, Some("k1".into()))),
                "{creds:?}"
            );
        }
    }
}
