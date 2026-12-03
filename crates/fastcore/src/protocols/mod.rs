//! IMAP, POP3 and ManageSieve over fastcore's stores: the sessions are
//! `mailrs-mail-protocols`; this is the storage they run on — accounts in
//! the embedded kevy, mail in the Maildir, UIDs and modseqs in the
//! embedded kevy, Sieve scripts in the network kevy.
//!
//! A mock namespace address (`{ns}@{mock domain}`) signs in to IMAP only,
//! with the namespace's SMTP token, and reads its mail read-only.

mod account;
mod folder_delete;
mod folders;
mod forget;
mod mock;
pub(crate) mod real;
mod sieve;
mod submitted;
#[cfg(test)]
mod tests;
mod trash;
mod watch;

use mailrs_mail_protocols::trash_view::TrashView;
use mailrs_mail_protocols::trash_view::held::HeldView;
use std::path::PathBuf;
use std::sync::Arc;

use mailrs_core_sidestate::families::mock as mock_store;
use mailrs_mail_protocols::backend::{Directory, Protocol, Result};
use mailrs_tls_reload::TlsState;

use account::FastcoreAccount;

use crate::FastcoreState;
use crate::imap::backend;

/// Start the five listeners over `state`, mail under `MAILRS_MAILDIR`.
pub(crate) fn spawn(state: Arc<FastcoreState>, tls: Option<TlsState>) {
    let dir = FastcoreDirectory {
        state,
        maildir_root: backend::maildir_root(),
    };
    let url = std::env::var("MAILRS_KEVY_URL").ok();
    let guard = mailrs_auth_guard::kevy::guard_for(url.as_deref());
    let guarded = Arc::new(mailrs_mail_protocols::Guarded::new(Arc::new(dir), guard));
    if let Some(url) = url {
        listen_for_signouts(url, guarded.clone());
    }
    mailrs_mail_protocols::spawn_all(guarded, tls);
}

/// Close the IMAP, POP3 and ManageSieve connections of an account whose
/// sign-ins are ended, and, each time the subscription is (re)made, those
/// of accounts cleared while it was down.
pub fn listen_for_signouts(
    kevy_url: String,
    guarded: Arc<mailrs_mail_protocols::Guarded<FastcoreDirectory>>,
) {
    let signins = guarded.signed_in();
    let runtime = tokio::runtime::Handle::current();
    guarded.start_device_checks();
    let devices = guarded.clone();
    let device_runtime = runtime.clone();
    mailrs_core_sidestate::keys::signout::listen(
        kevy_url,
        move |account| {
            signins.end(account);
        },
        move |account| {
            let account = account.to_owned();
            let devices = devices.clone();
            device_runtime.spawn(async move { devices.check_devices(&account).await });
        },
        move || {
            let dir = guarded.clone();
            runtime.spawn(async move { mailrs_mail_protocols::end_cleared(&dir).await });
        },
    );
}

/// The accounts IMAP, POP3 and ManageSieve sign in, over fastcore's
/// stores.
pub struct FastcoreDirectory {
    pub(crate) state: Arc<FastcoreState>,
    pub(crate) maildir_root: PathBuf,
}

impl FastcoreDirectory {
    /// Mail under `maildir_root` rather than `MAILRS_MAILDIR`.
    pub fn new(state: Arc<FastcoreState>, maildir_root: PathBuf) -> Self {
        Self {
            state,
            maildir_root,
        }
    }
}

impl Directory for FastcoreDirectory {
    type Account = TrashView<HeldView<FastcoreAccount>>;

    async fn must_end_session(&self, account: &str) -> bool {
        if mock_store::is_mock(account) {
            return false;
        }
        let Ok(Some(blob)) = self.state.mailbox.get_account_blob(account) else {
            return true;
        };
        #[derive(serde::Deserialize)]
        struct Status {
            identity: Option<mailrs_core_api::method::admin::AccountIdentity>,
            password_cleared_at: Option<i64>,
            active: Option<bool>,
        }
        let Ok(status) = serde_json::from_str::<Status>(&blob) else {
            return true;
        };
        status.active == Some(false)
            || status.password_cleared_at.is_some()
            || !mailrs_core_sidestate::families::mailbox_overrides::permits_read(
                self.state.net_url.clone(),
                status.identity,
            )
            .await
            .unwrap_or(false)
    }

    async fn password_cleared(&self, account: &str) -> bool {
        let Ok(Some(blob)) = self.state.mailbox.get_account_blob(account) else {
            return false;
        };
        serde_json::from_str::<serde_json::Value>(&blob)
            .is_ok_and(|v| v.get("password_cleared_at").is_some_and(|t| !t.is_null()))
    }

    fn hostname(&self) -> String {
        self.state
            .mailbox
            .store_ref()
            .get(b"hostname")
            .ok()
            .flatten()
            .and_then(|b| String::from_utf8(b).ok())
            .unwrap_or_else(|| "mailrs".into())
    }

    async fn login(
        &self,
        user: &str,
        password: &str,
        protocol: Protocol,
    ) -> Result<Option<Self::Account>> {
        if protocol == Protocol::Imap && mock_store::is_mock(user) {
            let account = mock::login(&self.state, user, password).await?;
            return Ok(account.map(|a| TrashView::new(HeldView::new(a))));
        }
        if !backend::verify_password(&self.state, user, password) {
            return Ok(None);
        }
        self.open(user, protocol).await
    }

    async fn open(&self, user: &str, protocol: Protocol) -> Result<Option<Self::Account>> {
        self.open_checked(user, protocol, None).await
    }

    async fn open_for_device(
        &self,
        user: &str,
        protocol: Protocol,
        owner: Option<[String; 2]>,
    ) -> Result<Option<Self::Account>> {
        self.open_checked(user, protocol, Some(owner)).await
    }
}

impl FastcoreDirectory {
    async fn open_checked(
        &self,
        user: &str,
        protocol: Protocol,
        device: Option<Option<[String; 2]>>,
    ) -> Result<Option<<Self as Directory>::Account>> {
        // the mock namespace signs in with its own token, never an app password
        use mailrs_core_routes::store::AccountStore;
        if mock_store::is_mock(user)
            || self
                .state
                .receive_only(user)
                .await
                .map_err(|e| std::io::Error::other(e.to_string()))?
        {
            return Ok(None);
        }
        let Some(blob) = self.state.mailbox.get_account_blob(user)? else {
            return Ok(None);
        };
        // Older embedded records omit active. Only an explicit false disables them.
        let record: serde_json::Value =
            serde_json::from_str(&blob).map_err(std::io::Error::other)?;
        if record
            .get("active")
            .is_some_and(|v| v.as_bool() != Some(true))
        {
            return Ok(None);
        }
        let identity: Option<mailrs_core_api::method::admin::AccountIdentity> =
            serde_json::from_value(record.get("identity").cloned().unwrap_or_default())
                .map_err(std::io::Error::other)?;
        if device.is_some_and(|expected| identity.map(|id| id.credential_owner()) != expected) {
            return Ok(None);
        }
        if !mailrs_core_sidestate::families::mailbox_overrides::permits_read(
            self.state.net_url.clone(),
            identity,
        )
        .await?
        {
            return Err(mailrs_mail_protocols::backend::Error::Refused(
                "Mailbox access denied".into(),
            ));
        }
        let account = real::RealAccount {
            state: self.state.clone(),
            user: user.to_string(),
            maildir_root: self.maildir_root.clone(),
        };
        let account = if protocol == Protocol::Imap {
            tokio::task::spawn_blocking(move || {
                account.ensure_default_folders()?;
                Ok::<_, mailrs_mail_protocols::backend::Error>(account)
            })
            .await
            .map_err(|error| std::io::Error::other(error.to_string()))??
        } else {
            account
        };
        Ok(Some(TrashView::new(HeldView::new(FastcoreAccount::Real(
            account,
        )))))
    }
}
