//! IMAP, POP3 and ManageSieve over the SQL store: the sessions are
//! `mailrs-mail-protocols`, the same ones fastcore serves; this is the
//! storage they run on — accounts in [`DomainStore`] (then `users.toml`,
//! then LDAP), mailboxes and messages in [`PgMailboxStore`], bodies in the
//! Maildir, Sieve scripts in the network kevy.

mod account;
#[cfg(test)]
mod tests;
mod watch;

use mailrs_mail_protocols::trash_view::TrashView;
use mailrs_mail_protocols::trash_view::held::HeldView;
use std::sync::Arc;

use mailrs_mail_protocols::backend::{Directory, Error, Protocol, Result};
use mailrs_mailbox::PgMailboxStore;

use crate::domain_store::DomainStore;
use crate::event_bus::EventBus;
use crate::ldap_auth::LdapConfig;
use crate::message_store::MessageStore;
use crate::users::UserStore;
pub(crate) use account::PgAccount;

pub(crate) struct PgDirectory {
    pub(crate) mailbox: Arc<PgMailboxStore>,
    pub(crate) domain: Option<Arc<DomainStore>>,
    pub(crate) users: Arc<UserStore>,
    pub(crate) ldap: Option<Arc<LdapConfig>>,
    pub(crate) message_store: Arc<dyn MessageStore>,
    pub(crate) events: EventBus,
    pub(crate) maildir_root: String,
    pub(crate) hostname: String,
    /// `MAILRS_KEVY_URL`, where Sieve scripts are kept.
    pub(crate) net_url: Option<String>,
}

impl PgDirectory {
    /// The account row's hash first, then `users.toml`, then LDAP. An
    /// inactive account, or one without a hash, signs in only through
    /// LDAP.
    async fn verify(&self, user: &str, password: &str) -> Result<bool> {
        let row = match &self.domain {
            Some(ds) => ds
                .credential_record(user)
                .await
                .map_err(|e| Error::Store(e.to_string()))?,
            None => None,
        };
        let by_row = match row {
            Some((account, hash)) => account.active && UserStore::verify_hash(password, &hash),
            None => {
                // the same argon2 work as a real account takes
                crate::users::dummy_verify(password);
                self.users.verify(user, password)
            }
        };
        if by_row {
            return Ok(true);
        }
        Ok(match &self.ldap {
            Some(ldap) => ldap.authenticate(user, password).await,
            None => false,
        })
    }
}

impl Directory for PgDirectory {
    type Account = TrashView<HeldView<PgAccount>>;

    async fn must_end_session(&self, account: &str) -> bool {
        let Some(domain) = &self.domain else {
            return true;
        };
        let Ok(Some((account, _))) = domain.credential_record(account).await else {
            return true;
        };
        !account.active
            || account.password_cleared_at.is_some()
            || !mailrs_core_sidestate::families::mailbox_overrides::permits_read(
                self.net_url.clone(),
                account.identity,
            )
            .await
            .unwrap_or(false)
    }

    async fn password_cleared(&self, account: &str) -> bool {
        let Some(domain) = &self.domain else {
            return false;
        };
        matches!(
            domain.credential_record(account).await,
            Ok(Some((a, _))) if a.password_cleared_at.is_some()
        )
    }

    fn hostname(&self) -> String {
        self.hostname.clone()
    }

    async fn login(
        &self,
        user: &str,
        password: &str,
        protocol: Protocol,
    ) -> Result<Option<Self::Account>> {
        if !self.verify(user, password).await? {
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

impl PgDirectory {
    async fn open_checked(
        &self,
        user: &str,
        _protocol: Protocol,
        device: Option<Option<[String; 2]>>,
    ) -> Result<Option<<Self as Directory>::Account>> {
        let Some(ds) = &self.domain else {
            return Ok(None);
        };
        let Some((account, _)) = ds
            .credential_record(user)
            .await
            .map_err(|e| Error::Store(e.to_string()))?
        else {
            return Ok(None);
        };
        if !account.active
            || device.is_some_and(|expected| {
                account.identity.map(|id| id.credential_owner()) != expected
            })
            || ds
                .receive_only(user)
                .await
                .map_err(|e| Error::Store(e.to_string()))?
        {
            return Ok(None);
        }
        if !mailrs_core_sidestate::families::mailbox_overrides::permits_read(
            self.net_url.clone(),
            account.identity,
        )
        .await?
        {
            return Err(Error::Refused("Mailbox access denied".into()));
        }
        self.mailbox
            .ensure_default_mailboxes(user)
            .await
            .map_err(|e| Error::Store(e.to_string()))?;
        Ok(Some(TrashView::new(HeldView::new(PgAccount::new(
            self, user,
        )))))
    }
}
