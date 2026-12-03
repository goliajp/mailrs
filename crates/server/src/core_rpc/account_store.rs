//! The SQL store's side of accounts, for the shared routes.

use mailrs_core_api::method::admin::{AccountWire, AccountWithHashWire};
use mailrs_core_routes::store::{AccountPatch, AccountStore, NewAccount, StoreError, StoreResult};

use super::CoreRpcState;
use crate::domain_store::Account;

fn failed(e: impl std::fmt::Display) -> StoreError {
    StoreError(e.to_string())
}

fn wire(a: Account) -> AccountWire {
    AccountWire {
        identity: a.identity,
        address: a.address,
        domain: a.domain,
        display_name: a.display_name,
        active: a.active,
        created_at: a.created_at,
        quota_bytes: a.quota_bytes,
        recovery_email: match a.recovery_email.is_empty() {
            true => None,
            false => Some(a.recovery_email),
        },
        password_cleared_at: a.password_cleared_at,
        password_cleared_by: a.password_cleared_by,
    }
}

impl AccountStore for CoreRpcState {
    fn net_configured(&self) -> bool {
        self.net_url.is_some()
    }

    async fn receive_only(&self, address: &str) -> StoreResult<bool> {
        self.domain.receive_only(address).await.map_err(failed)
    }

    async fn exists(&self, address: &str) -> StoreResult<bool> {
        super::purge_store::is_account(self, address).await
    }

    async fn account(&self, address: &str) -> StoreResult<Option<AccountWithHashWire>> {
        let found = self
            .domain
            .credential_record(address)
            .await
            .map_err(failed)?;
        Ok(found.map(|(a, hash)| AccountWithHashWire {
            public: wire(a),
            password_hash: Some(hash),
        }))
    }

    async fn accounts(&self) -> StoreResult<Vec<AccountWire>> {
        let rows = self.domain.list_accounts().await.map_err(failed)?;
        Ok(rows.into_iter().map(wire).collect())
    }

    async fn insert_account(&self, new: &NewAccount<'_>) -> StoreResult<bool> {
        // the accounts row references its domain, which a freshly migrated
        // core may not have yet
        if !new.domain.is_empty() {
            sqlx::query("INSERT INTO domains (name) VALUES ($1) ON CONFLICT DO NOTHING")
                .bind(new.domain)
                .execute(&self.pool)
                .await
                .map_err(failed)?;
        }
        self.domain
            .add_account_with_identity(
                new.address,
                new.domain,
                new.display_name,
                new.password_hash,
                new.identity,
                new.active,
            )
            .await
            .map_err(failed)
    }

    fn maildir_root(&self) -> &std::path::Path {
        std::path::Path::new(&self.maildir_root)
    }

    /// The deleted account stays in its row, marked, for a restore.
    async fn record_for_restore(&self, _address: &str) -> StoreResult<Option<String>> {
        Ok(None)
    }

    async fn drop_account(&self, address: &str, now: i64) -> StoreResult<()> {
        self.domain
            .remove_account(address, now)
            .await
            .map(|_| ())
            .map_err(failed)
    }

    async fn ensure_identity(
        &self,
        address: &str,
    ) -> StoreResult<Option<mailrs_core_api::method::admin::AccountIdentity>> {
        use mailrs_core_api::method::admin::AccountIdentity;
        let id = AccountIdentity::generate();
        sqlx::query("UPDATE accounts SET principal_id=$1, mailbox_resource_id=$2
            WHERE address=$3 AND deleted_at IS NULL AND principal_id IS NULL AND mailbox_resource_id IS NULL")
            .bind(id.principal_id.0.to_string()).bind(id.mailbox_id.0.to_string()).bind(address)
            .execute(&self.pool).await.map_err(failed)?;
        match self
            .domain
            .credential_record(address)
            .await
            .map_err(failed)?
        {
            Some((account, _)) => account
                .identity
                .map(Some)
                .ok_or_else(|| StoreError("identity assignment not visible".into())),
            None => Ok(None),
        }
    }

    async fn patch_account(&self, address: &str, patch: AccountPatch<'_>) -> StoreResult<bool> {
        let d = &self.domain;
        let done = match patch {
            AccountPatch::Profile(profile) => d.set_account_profile(address, profile).await,
            AccountPatch::DisplayName(name) => d.update_account_display_name(address, name).await,
            AccountPatch::Quota(bytes) => d.set_quota(address, bytes).await,
            AccountPatch::RecoveryEmail(email) => d.update_recovery_email(address, email).await,
            AccountPatch::PasswordHash(hash) => d.set_password_hash(address, hash).await,
            AccountPatch::ClearPassword { by, at } => d.clear_password(address, by, at).await,
        };
        done.map_err(failed)
    }

    /// The row never left; restoring clears its `deleted_at`.
    async fn import_password(
        &self,
        address: &str,
        identity: mailrs_core_api::method::admin::AccountIdentity,
        active: bool,
        hash: &str,
    ) -> StoreResult<bool> {
        self.domain
            .import_password(address, identity, active, hash)
            .await
            .map_err(failed)
    }

    async fn deleted_identity(
        &self,
        address: &str,
        _kept: Option<&str>,
    ) -> StoreResult<Option<mailrs_core_api::method::admin::AccountIdentity>> {
        self.domain.deleted_identity(address).await.map_err(failed)
    }

    async fn bring_back(&self, address: &str, _kept: Option<String>) -> StoreResult<bool> {
        self.domain.restore_account(address).await.map_err(failed)
    }
}
