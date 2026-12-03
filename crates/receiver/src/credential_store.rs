//! Where submission auth finds an account's password hash when the
//! accounts live in another process.
//!
//! In the split topology the accounts are in fastcore's embedded kevy,
//! which only fastcore can open. webapi's login and fastcore's IMAP read
//! the same record; this asks fastcore for it over core RPC, so a
//! password that signs in to the web UI also authenticates on 587 / 465.

use crate::AccountStoreError;

#[async_trait::async_trait]
pub trait CredentialStore: Send + Sync {
    /// Whether a credential issued elsewhere can be used with this name.
    /// App passwords require a live local account. LDAP and users.toml
    /// may supply their own principal unless the directory reserves it.
    async fn permits_identity(
        &self,
        address: &str,
        require_local: bool,
    ) -> Result<bool, AccountStoreError>;

    /// An independent credential must match its issuing mailbox identity.
    async fn permits_device(
        &self,
        address: &str,
        owner: Option<[String; 2]>,
    ) -> Result<bool, AccountStoreError> {
        if owner.is_some() {
            return Ok(false);
        }
        self.permits_identity(address, true).await
    }

    /// The argon2 hash for `address`, `None` when there is no such account.
    async fn password_hash(&self, address: &str) -> Result<Option<String>, AccountStoreError>;

    /// What `address` may do, `None` when there is no such account.
    async fn effective_permissions(
        &self,
        address: &str,
    ) -> Result<
        Option<mailrs_core_api::method::admin::EffectivePermissionsResponse>,
        AccountStoreError,
    >;

    /// Whether an administrator has cleared `address`'s password: `false`
    /// for no such account.
    async fn password_cleared(&self, address: &str) -> Result<bool, AccountStoreError>;
}

/// Reads `GET /v1/admin/accounts/{address}/credentials` from the core.
pub struct CoreCredentialStore {
    client: mailrs_core_api::client::Client,
}

impl CoreCredentialStore {
    pub fn new(base_url: String, secret: String) -> Self {
        Self {
            client: mailrs_core_api::client::Client::new(base_url, secret),
        }
    }
}

#[async_trait::async_trait]
impl CredentialStore for CoreCredentialStore {
    async fn permits_device(
        &self,
        address: &str,
        owner: Option<[String; 2]>,
    ) -> Result<bool, AccountStoreError> {
        use mailrs_core_api::error::CoreApiError;
        match self.client.login_principal(address).await {
            Ok(p) => Ok(p.active && p.identity.map(|id| id.credential_owner()) == owner),
            Err(CoreApiError::Forbidden | CoreApiError::NotFound(_)) => Ok(false),
            Err(e) => Err(AccountStoreError::Backend(e.to_string())),
        }
    }

    async fn permits_identity(
        &self,
        address: &str,
        require_local: bool,
    ) -> Result<bool, AccountStoreError> {
        use mailrs_core_api::error::CoreApiError;
        match self.client.login_active(address).await {
            Ok(active) => Ok(active),
            Err(CoreApiError::Forbidden) => Ok(false),
            Err(CoreApiError::NotFound(_)) => Ok(!require_local),
            Err(e) => Err(AccountStoreError::Backend(e.to_string())),
        }
    }

    async fn password_hash(&self, address: &str) -> Result<Option<String>, AccountStoreError> {
        match self.client.get_account_with_hash(address).await {
            Ok(account) if account.public.active => Ok(account.password_hash),
            Ok(_) | Err(mailrs_core_api::error::CoreApiError::Forbidden) => Ok(None),
            Err(mailrs_core_api::error::CoreApiError::NotFound(_)) => Ok(None),
            Err(e) => Err(AccountStoreError::Backend(e.to_string())),
        }
    }

    async fn effective_permissions(
        &self,
        address: &str,
    ) -> Result<
        Option<mailrs_core_api::method::admin::EffectivePermissionsResponse>,
        AccountStoreError,
    > {
        match self.client.effective_permissions(address).await {
            Ok(p) => Ok(Some(p)),
            Err(mailrs_core_api::error::CoreApiError::NotFound(_)) => Ok(None),
            Err(e) => Err(AccountStoreError::Backend(e.to_string())),
        }
    }

    async fn password_cleared(&self, address: &str) -> Result<bool, AccountStoreError> {
        match self.client.get_account_with_hash(address).await {
            Ok(account) => Ok(account.public.password_cleared_at.is_some()),
            Err(mailrs_core_api::error::CoreApiError::NotFound(_)) => Ok(false),
            Err(e) => Err(AccountStoreError::Backend(e.to_string())),
        }
    }
}
