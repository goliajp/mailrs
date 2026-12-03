//! Account CRUD handlers + L3 in-process cache pre-load.

use mailrs_core_api::method::admin::AccountIdentity;
use std::time::Instant;

use super::{Account, CACHE_TTL_SECS, CachedAccount, DomainStore, Result};

impl DomainStore {
    /// preload all accounts into process cache for L3 degradation
    pub async fn preload_accounts(&self) {
        let Ok(pool) = self.pg() else { return };
        let rows = sqlx::query_as::<_, AccountRow>(
            "SELECT address, domain, display_name, active, \
             EXTRACT(EPOCH FROM created_at)::bigint, quota_bytes, password_hash, recovery_email, \
             password_cleared_at, password_cleared_by, principal_id, mailbox_resource_id \
             FROM accounts WHERE deleted_at IS NULL",
        )
        .fetch_all(pool)
        .await;

        if let Ok(rows) = rows {
            for row in rows {
                let (account, password_hash) = match account_of(row) {
                    Ok(account) => account,
                    Err(e) => {
                        tracing::error!(error = %e, "account cache preload skipped damaged row");
                        continue;
                    }
                };
                self.account_cache.insert(
                    account.address.clone(),
                    CachedAccount {
                        account,
                        password_hash,
                        cached_at: Instant::now(),
                    },
                );
            }
        }
    }

    pub async fn list_accounts(&self) -> Result<Vec<Account>> {
        let pool = self.pg()?;
        let rows = sqlx::query_as::<_, AccountRow>(
            "SELECT address, domain, display_name, active, \
             EXTRACT(EPOCH FROM created_at)::bigint, quota_bytes, password_hash, recovery_email, \
             password_cleared_at, password_cleared_by, principal_id, mailbox_resource_id \
             FROM accounts WHERE deleted_at IS NULL ORDER BY address",
        )
        .fetch_all(pool)
        .await?;

        rows.into_iter()
            .map(|row| account_of(row).map(|r| r.0))
            .collect()
    }

    #[cfg(test)]
    pub(crate) async fn add_account(
        &self,
        address: &str,
        domain: &str,
        display_name: &str,
        password_hash: &str,
        _now: i64,
    ) -> Result<bool> {
        self.add_account_with_identity(
            address,
            domain,
            display_name,
            password_hash,
            AccountIdentity::generate(),
            true,
        )
        .await
    }

    pub(crate) async fn add_account_with_identity(
        &self,
        address: &str,
        domain: &str,
        display_name: &str,
        password_hash: &str,
        identity: AccountIdentity,
        active: bool,
    ) -> Result<bool> {
        let pool = self.pg()?;
        let inserted: Option<(bool, i64, i64, String)> = sqlx::query_as(
            "INSERT INTO accounts (address, domain, display_name, password_hash, quota_bytes, principal_id, mailbox_resource_id, active) \
             VALUES ($1, $2, $3, $4, $5, $6, $7, $8) \
             ON CONFLICT DO NOTHING \
             RETURNING active, EXTRACT(EPOCH FROM created_at)::bigint, quota_bytes, recovery_email",
        )
        .bind(address)
        .bind(domain)
        .bind(display_name)
        .bind(password_hash)
        .bind(mailrs_core_api::method::admin::DEFAULT_QUOTA_BYTES)
        .bind(identity.principal_id.0.to_string())
        .bind(identity.mailbox_id.0.to_string())
        .bind(active)
        .fetch_optional(pool)
        .await?;

        let Some((active, created_epoch, quota_bytes, recovery_email)) = inserted else {
            return Ok(false);
        };

        // update caches with actual PG state
        let account = Account {
            identity: Some(identity),
            address: address.to_string(),
            domain: domain.to_string(),
            display_name: display_name.to_string(),
            active,
            created_at: created_epoch,
            quota_bytes,
            recovery_email,
            password_cleared_at: None,
            password_cleared_by: None,
        };
        self.account_cache.insert(
            address.to_string(),
            CachedAccount {
                account,
                password_hash: password_hash.to_string(),
                cached_at: Instant::now(),
            },
        );
        self.kevy_del(&format!("acct:{address}"));

        Ok(true)
    }

    pub async fn update_account_display_name(
        &self,
        address: &str,
        display_name: &str,
    ) -> Result<bool> {
        let pool = self.pg()?;
        let rows = sqlx::query(
            "UPDATE accounts SET display_name = $2 WHERE address = $1 AND deleted_at IS NULL",
        )
        .bind(address)
        .bind(display_name)
        .execute(pool)
        .await?
        .rows_affected();
        if rows > 0 {
            // invalidate caches
            self.account_cache.remove(address);
            self.kevy_del(&format!("acct:{address}"));
        }
        Ok(rows > 0)
    }

    /// Read the authoritative directory for authentication and revocation.
    pub async fn credential_record(&self, address: &str) -> Result<Option<(Account, String)>> {
        let row = sqlx::query_as::<_, AccountRow>(
            "SELECT address, domain, display_name, active, \
             EXTRACT(EPOCH FROM created_at)::bigint, quota_bytes, password_hash, recovery_email, \
             password_cleared_at, password_cleared_by, principal_id, mailbox_resource_id \
             FROM accounts WHERE address = $1 AND deleted_at IS NULL",
        )
        .bind(address)
        .fetch_optional(self.pg()?)
        .await?;
        row.map(account_of).transpose()
    }

    pub async fn get_account_with_hash(&self, address: &str) -> Result<Option<(Account, String)>> {
        // try kevy cache
        let cache_key = format!("acct:{address}");
        if let Some(cached) = self.kevy_get::<CachedAccount>(&cache_key) {
            return Ok(Some((cached.account, cached.password_hash)));
        }

        // try PG
        if self.pg().is_ok() {
            if let Some((account, hash)) = self.credential_record(address).await? {
                let cached = CachedAccount {
                    account: account.clone(),
                    password_hash: hash.clone(),
                    cached_at: Instant::now(),
                };
                // backfill caches
                self.kevy_set(&cache_key, &cached, 300);
                self.account_cache.insert(address.to_string(), cached);
                return Ok(Some((account, hash)));
            }
            return Ok(None);
        }

        // L3 fallback: process cache
        if let Some(entry) = self.account_cache.get(address) {
            if entry.cached_at.elapsed().as_secs() < CACHE_TTL_SECS {
                return Ok(Some((entry.account.clone(), entry.password_hash.clone())));
            }
            drop(entry);
            self.account_cache.remove(address);
        }

        Ok(None)
    }

    /// Mark the account deleted at `now`. The row stays, and with it every
    /// row that references it (sieve, calendars, contacts, keys, group
    /// memberships), so a restore brings them back; the purge deletes it.
    /// Every read and write of accounts leaves a deleted row alone.
    pub async fn remove_account(&self, address: &str, now: i64) -> Result<bool> {
        let pool = self.pg()?;
        let res = sqlx::query(
            "UPDATE accounts SET deleted_at = $2 WHERE address = $1 AND deleted_at IS NULL",
        )
        .bind(address)
        .bind(now)
        .execute(pool)
        .await?;
        self.forget_account(address);
        Ok(res.rows_affected() > 0)
    }

    pub async fn deleted_identity(&self, address: &str) -> Result<Option<AccountIdentity>> {
        let row: Option<(Option<String>, Option<String>)> = sqlx::query_as(
            "SELECT principal_id, mailbox_resource_id FROM accounts WHERE address=$1 AND deleted_at IS NOT NULL",
        ).bind(address).fetch_optional(self.pg()?).await?;
        let Some((principal, mailbox)) = row else {
            return Ok(None);
        };
        AccountIdentity::from_columns(principal.as_deref(), mailbox.as_deref())
            .map_err(super::StoreError::AccountIdentity)
    }

    /// Bring a deleted account's row back. `false` when there is no
    /// deleted row for `address`.
    pub async fn restore_account(&self, address: &str) -> Result<bool> {
        let pool = self.pg()?;
        let res = sqlx::query(
            "UPDATE accounts SET deleted_at = NULL WHERE address = $1 AND deleted_at IS NOT NULL",
        )
        .bind(address)
        .execute(pool)
        .await?;
        self.forget_account(address);
        Ok(res.rows_affected() > 0)
    }

    fn forget_account(&self, address: &str) {
        self.account_cache.remove(address);
        self.kevy_del(&format!("acct:{address}"));
        self.kevy_del(&format!("perms:{address}"));
    }

    pub async fn set_account_profile(
        &self,
        address: &str,
        profile: &mailrs_core_api::method::admin::AccountProfilePatch,
    ) -> Result<bool> {
        let rows = sqlx::query("UPDATE accounts SET display_name = COALESCE($2, display_name), recovery_email = COALESCE($3, recovery_email) WHERE address = $1 AND deleted_at IS NULL")
            .bind(address).bind(profile.display_name.as_deref()).bind(profile.recovery_email.as_deref())
            .execute(self.pg()?).await?.rows_affected();
        if rows > 0 {
            self.forget_account(address);
        }
        Ok(rows > 0)
    }

    pub async fn set_quota(&self, address: &str, quota_bytes: i64) -> Result<bool> {
        let pool = self.pg()?;
        let res = sqlx::query(
            "UPDATE accounts SET quota_bytes = $1 WHERE address = $2 AND deleted_at IS NULL",
        )
        .bind(quota_bytes)
        .bind(address)
        .execute(pool)
        .await?;
        // invalidate caches
        if let Some(mut entry) = self.account_cache.get_mut(address) {
            entry.account.quota_bytes = quota_bytes;
        }
        self.kevy_del(&format!("acct:{address}"));
        Ok(res.rows_affected() > 0)
    }

    pub async fn update_recovery_email(&self, address: &str, recovery_email: &str) -> Result<bool> {
        let pool = self.pg()?;
        let res = sqlx::query(
            "UPDATE accounts SET recovery_email = $1 WHERE address = $2 AND deleted_at IS NULL",
        )
        .bind(recovery_email)
        .bind(address)
        .execute(pool)
        .await?;
        // invalidate caches
        if let Some(mut entry) = self.account_cache.get_mut(address) {
            entry.account.recovery_email = recovery_email.to_string();
        }
        self.kevy_del(&format!("acct:{address}"));
        Ok(res.rows_affected() > 0)
    }

    /// Set an already-Argon2-hashed password (webapi hashes plaintext
    /// before the RPC, mirroring fastcore's set_password route so the
    /// two cores accept identical requests).
    pub async fn set_password_hash(&self, address: &str, password_hash: &str) -> Result<bool> {
        let pool = self.pg()?;
        // a password set is no longer a password cleared
        let res = sqlx::query(
            "UPDATE accounts SET password_hash = $1, \
             password_cleared_at = NULL, password_cleared_by = NULL \
             WHERE address = $2 AND deleted_at IS NULL",
        )
        .bind(password_hash)
        .bind(address)
        .execute(pool)
        .await?;
        self.account_cache.remove(address);
        self.kevy_del(&format!("acct:{address}"));
        Ok(res.rows_affected() > 0)
    }

    pub(crate) async fn import_password(
        &self,
        address: &str,
        identity: AccountIdentity,
        active: bool,
        hash: &str,
    ) -> Result<bool> {
        let result = sqlx::query(
            "UPDATE accounts SET
            password_cleared_at = CASE WHEN password_hash=$1 THEN password_cleared_at ELSE NULL END,
            password_cleared_by = CASE WHEN password_hash=$1 THEN password_cleared_by ELSE NULL END,
            password_hash=$1 WHERE address=$2 AND principal_id=$3 AND mailbox_resource_id=$4
            AND active=$5 AND deleted_at IS NULL",
        )
        .bind(hash)
        .bind(address)
        .bind(identity.principal_id.0.to_string())
        .bind(identity.mailbox_id.0.to_string())
        .bind(active)
        .execute(self.pg()?)
        .await?;
        self.account_cache.remove(address);
        self.kevy_del(&format!("acct:{address}"));
        Ok(result.rows_affected() == 1)
    }

    /// Empty the hash, so no password signs in, and record when and by
    /// whom. `false` for an unknown account.
    pub async fn clear_password(&self, address: &str, by: &str, now: i64) -> Result<bool> {
        let pool = self.pg()?;
        let res = sqlx::query(
            "UPDATE accounts SET password_hash = '', \
             password_cleared_at = $1, password_cleared_by = $2 \
             WHERE address = $3 AND deleted_at IS NULL",
        )
        .bind(now)
        .bind(by)
        .bind(address)
        .execute(pool)
        .await?;
        self.account_cache.remove(address);
        self.kevy_del(&format!("acct:{address}"));
        Ok(res.rows_affected() > 0)
    }
}

/// address, domain, display_name, active, created_at, quota_bytes,
/// password_hash, recovery_email, password_cleared_at, password_cleared_by
type AccountRow = (
    String,
    String,
    String,
    bool,
    i64,
    i64,
    String,
    String,
    Option<i64>,
    Option<String>,
    Option<String>,
    Option<String>,
);

fn account_of(row: AccountRow) -> Result<(Account, String)> {
    let (
        address,
        domain,
        display_name,
        active,
        created_at,
        quota_bytes,
        password_hash,
        recovery_email,
        password_cleared_at,
        password_cleared_by,
        principal_id,
        mailbox_resource_id,
    ) = row;
    let account = Account {
        identity: AccountIdentity::from_columns(
            principal_id.as_deref(),
            mailbox_resource_id.as_deref(),
        )
        .map_err(super::StoreError::AccountIdentity)?,
        address,
        domain,
        display_name,
        active,
        created_at,
        quota_bytes,
        recovery_email,
        password_cleared_at,
        password_cleared_by,
    };
    Ok((account, password_hash))
}
