//! The kevy store's side of accounts, for the shared routes. An account is
//! one JSON blob per address.

use mailrs_core_api::method::admin::{AccountWire, AccountWithHashWire};
use mailrs_core_routes::store::{AccountPatch, AccountStore, NewAccount, StoreError, StoreResult};
use serde_json::{Map, Value};

use crate::FastcoreState;

/// What the delete keeps beside the purge mark and a restore puts back: the
/// account blob, with the password hash and settings in it, and the
/// permissions blob.
#[derive(serde::Deserialize, serde::Serialize)]
struct Record {
    account: String,
    perms: Option<String>,
}

fn parsed(address: &str, blob: &str) -> StoreResult<AccountWithHashWire> {
    serde_json::from_str(blob).map_err(|e| StoreError(format!("account {address}: {e}")))
}

impl AccountStore for FastcoreState {
    fn net_configured(&self) -> bool {
        self.net_url.is_some()
    }

    async fn receive_only(&self, address: &str) -> StoreResult<bool> {
        let store = self.alias_store.clone();
        let addr = address.to_owned();
        Ok(
            tokio::task::spawn_blocking(move || store.receive_only(&addr))
                .await
                .map_err(|e| StoreError(e.to_string()))??,
        )
    }

    async fn exists(&self, address: &str) -> StoreResult<bool> {
        Ok(self.mailbox.get_account_blob(address)?.is_some())
    }

    async fn account(&self, address: &str) -> StoreResult<Option<AccountWithHashWire>> {
        match self.mailbox.get_account_blob(address)? {
            Some(blob) => parsed(address, &blob).map(Some),
            None => Ok(None),
        }
    }

    async fn accounts(&self) -> StoreResult<Vec<AccountWire>> {
        let mut items = Vec::new();
        for address in self.mailbox.list_account_addresses()? {
            let Some(blob) = self.mailbox.get_account_blob(&address)? else {
                continue;
            };
            // one damaged record leaves the rest of the list readable
            match parsed(&address, &blob) {
                Ok(a) => items.push(a.public),
                Err(e) => tracing::warn!(error = %e, "account skipped"),
            }
        }
        Ok(items)
    }

    async fn migration_accounts(&self) -> StoreResult<Vec<AccountWire>> {
        use mailrs_mailbox_kevy::keys::ACCOUNT_PREFIX;
        use std::collections::BTreeSet;
        let indexed: BTreeSet<_> = self.mailbox.list_account_addresses()?.into_iter().collect();
        let mut actual = BTreeSet::new();
        let mut items = Vec::new();
        let keys = self
            .mailbox
            .store_ref()
            .keys_iter(Some(b"mailrs:account:*"));
        for key in keys {
            let address = std::str::from_utf8(
                key.strip_prefix(ACCOUNT_PREFIX)
                    .ok_or_else(|| StoreError("unexpected account key".into()))?,
            )
            .map_err(|_| StoreError("non-UTF8 account key".into()))?;
            if let Some(owner) = address.strip_suffix(":perms") {
                if !indexed.contains(owner) {
                    return Err(StoreError(format!(
                        "permissions without indexed account at {owner}"
                    )));
                }
                continue;
            }
            let row = self
                .account(address)
                .await?
                .ok_or_else(|| StoreError(format!("missing account blob at {address}")))?;
            if row.public.address != address || !actual.insert(address.to_owned()) {
                return Err(StoreError(format!("inconsistent account at {address}")));
            }
            items.push(row.public);
        }
        if actual != indexed {
            return Err(StoreError(
                "account index and mailbox directory disagree".into(),
            ));
        }
        items.sort_unstable_by(|a, b| a.address.cmp(&b.address));
        Ok(items)
    }

    async fn insert_account(&self, new: &NewAccount<'_>) -> StoreResult<bool> {
        let blob = serde_json::json!({
            "identity": new.identity,
            "address": new.address,
            "domain": new.domain,
            "display_name": new.display_name,
            "active": new.active,
            "created_at": new.created_at,
            "quota_bytes": new.quota_bytes,
            "recovery_email": null,
            "password_hash": new.password_hash,
        });
        let perms = serde_json::json!({
            "address": new.address,
            "permissions": Vec::<String>::new(),
            "groups": Vec::<Value>::new(),
            "is_super": false,
            "send_as": Vec::<String>::new(),
        });
        if !self.mailbox.insert_account_with_permissions(
            new.address,
            &blob.to_string(),
            Some(&perms.to_string()),
        )? {
            return Ok(false);
        }
        // the domain dropdowns read the domain index
        if !new.domain.is_empty()
            && let Err(e) = self.mailbox.upsert_domain(new.domain, new.created_at)
        {
            tracing::warn!(error = %e, domain = %new.domain, "domain not indexed for a new account");
        }
        Ok(true)
    }

    fn maildir_root(&self) -> &std::path::Path {
        std::path::Path::new(&self.maildir_root)
    }

    /// The account blob, with the password hash and settings in it, and the
    /// permissions blob: what the delete drops and a restore puts back.
    async fn record_for_restore(&self, address: &str) -> StoreResult<Option<String>> {
        use mailrs_mailbox_kevy::keys;
        let account = keys::account(address);
        let permissions = keys::account_permissions(address);
        let pair = self
            .mailbox
            .store_ref()
            .atomic(|ctx| {
                let Some(blob) = ctx.hget(account.as_bytes(), b"blob")? else {
                    return Ok(None);
                };
                Ok(Some((blob, ctx.get(permissions.as_bytes())?)))
            })
            .map_err(|error| StoreError(format!("account {address}: {error}")))?;
        let Some((blob, permissions)) = pair else {
            return Ok(None);
        };
        let decode = |bytes| String::from_utf8(bytes).map_err(|e| StoreError(e.to_string()));
        serde_json::to_string(&Record {
            account: decode(blob)?,
            perms: permissions.map(decode).transpose()?,
        })
        .map(Some)
        .map_err(|e| StoreError(e.to_string()))
    }

    async fn drop_account(&self, address: &str, _now: i64) -> StoreResult<()> {
        self.mailbox.delete_account(address)?;
        Ok(())
    }

    async fn ensure_identity(
        &self,
        address: &str,
    ) -> StoreResult<Option<mailrs_core_api::method::admin::AccountIdentity>> {
        use mailrs_core_api::method::admin::AccountIdentity;
        let key = mailrs_mailbox_kevy::keys::account(address);
        self.mailbox
            .store_ref()
            .atomic(|ctx| {
                let Some(raw) = ctx.hget(key.as_bytes(), b"blob")? else {
                    return Ok(None);
                };
                let mut fields: Map<String, Value> =
                    serde_json::from_slice(&raw).map_err(std::io::Error::from)?;
                if let Some(stored) = fields.get("identity").filter(|v| !v.is_null()) {
                    let identity =
                        serde_json::from_value(stored.clone()).map_err(std::io::Error::from)?;
                    return Ok(Some(identity));
                }
                let identity = AccountIdentity::generate();
                if !mailrs_mailbox_kevy::claim_identity(
                    ctx,
                    address,
                    &identity.principal_id.0.to_string(),
                    &identity.mailbox_id.0.to_string(),
                )? {
                    return Err(std::io::Error::other("generated identity already used").into());
                }
                fields.insert(
                    "identity".into(),
                    serde_json::to_value(identity).map_err(std::io::Error::from)?,
                );
                let updated = serde_json::to_vec(&fields).map_err(std::io::Error::from)?;
                ctx.hset(key.as_bytes(), &[(b"blob".as_slice(), updated.as_slice())])?;
                Ok(Some(identity))
            })
            .map_err(|e| StoreError(format!("account {address}: {e}")))
    }

    async fn patch_account(&self, address: &str, patch: AccountPatch<'_>) -> StoreResult<bool> {
        let key = mailrs_mailbox_kevy::keys::account(address);
        self.mailbox
            .store_ref()
            .atomic(|ctx| {
                let Some(bytes) = ctx.hget(key.as_bytes(), b"blob")? else {
                    return Ok(false);
                };
                let mut fields: Map<String, Value> =
                    serde_json::from_slice(&bytes).map_err(std::io::Error::from)?;
                // AccountPatch changes only fields outside the account indexes.
                apply(&mut fields, patch);
                let updated = serde_json::to_vec(&fields).map_err(std::io::Error::from)?;
                ctx.hset(key.as_bytes(), &[(b"blob".as_slice(), updated.as_slice())])?;
                Ok(true)
            })
            .map_err(|error| StoreError(format!("account {address}: {error}")))
    }

    async fn import_password(
        &self,
        address: &str,
        identity: mailrs_core_api::method::admin::AccountIdentity,
        active: bool,
        hash: &str,
    ) -> StoreResult<bool> {
        let key = mailrs_mailbox_kevy::keys::account(address);
        self.mailbox
            .store_ref()
            .atomic(|ctx| {
                let Some(raw) = ctx.hget(key.as_bytes(), b"blob")? else {
                    return Ok(false);
                };
                let mut fields: Map<String, Value> =
                    serde_json::from_slice(&raw).map_err(std::io::Error::from)?;
                if fields.get("identity")
                    != Some(&serde_json::to_value(identity).map_err(std::io::Error::from)?)
                    || fields.get("active") != Some(&Value::Bool(active))
                {
                    return Ok(false);
                }
                if fields.get("password_hash").and_then(Value::as_str) != Some(hash) {
                    apply(&mut fields, AccountPatch::PasswordHash(hash));
                    let updated = serde_json::to_vec(&fields).map_err(std::io::Error::from)?;
                    ctx.hset(key.as_bytes(), &[(b"blob".as_slice(), updated.as_slice())])?;
                }
                Ok(true)
            })
            .map_err(|e| StoreError(format!("account {address}: {e}")))
    }

    async fn deleted_identity(
        &self,
        address: &str,
        kept: Option<&str>,
    ) -> StoreResult<Option<mailrs_core_api::method::admin::AccountIdentity>> {
        let Some(raw) = kept else {
            return Ok(None);
        };
        let record: Record = serde_json::from_str(raw).map_err(|e| StoreError(e.to_string()))?;
        // Parked pre-v3 blobs can omit fields now required by the directory API.
        // Decode only the owner needed to revoke service grants before restoration.
        #[derive(serde::Deserialize)]
        struct ParkedOwner {
            identity: Option<mailrs_core_api::method::admin::AccountIdentity>,
        }
        serde_json::from_str::<ParkedOwner>(&record.account)
            .map(|owner| owner.identity)
            .map_err(|e| StoreError(format!("parked account {address}: {e}")))
    }

    async fn bring_back(&self, address: &str, kept: Option<String>) -> StoreResult<bool> {
        let Some(record) = kept
            .as_deref()
            .and_then(|k| serde_json::from_str::<Record>(k).ok())
        else {
            return Ok(false);
        };
        Ok(self.mailbox.insert_account_with_permissions(
            address,
            &record.account,
            record.perms.as_deref(),
        )?)
    }
}

fn apply(obj: &mut Map<String, Value>, patch: AccountPatch<'_>) {
    match patch {
        AccountPatch::Profile(profile) => {
            if let Some(name) = &profile.display_name {
                obj.insert("display_name".into(), name.as_str().into());
            }
            if let Some(email) = &profile.recovery_email {
                obj.insert("recovery_email".into(), email.as_str().into());
            }
        }
        AccountPatch::DisplayName(name) => {
            obj.insert("display_name".into(), name.into());
        }
        AccountPatch::Quota(bytes) => {
            obj.insert("quota_bytes".into(), bytes.into());
        }
        AccountPatch::RecoveryEmail(email) => {
            obj.insert("recovery_email".into(), email.into());
        }
        AccountPatch::PasswordHash(hash) => {
            obj.insert("password_hash".into(), hash.into());
            obj.remove("password_cleared_at");
            obj.remove("password_cleared_by");
        }
        AccountPatch::ClearPassword { by, at } => {
            obj.insert("password_hash".into(), String::new().into());
            obj.insert("password_cleared_at".into(), at.into());
            obj.insert("password_cleared_by".into(), by.into());
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[tokio::test]
    async fn migration_inventory_fails_on_damaged_or_unindexed_accounts() {
        let state = crate::tests::fresh_state();
        let address = "migration@example.test";
        let row = NewAccount {
            active: true,
            identity: mailrs_core_api::method::admin::AccountIdentity::generate(),
            address,
            domain: "example.test",
            display_name: "Migration",
            password_hash: "",
            created_at: 1,
            quota_bytes: 1024,
        };
        assert!(state.insert_account(&row).await.unwrap());
        assert_eq!(state.migration_accounts().await.unwrap().len(), 1);
        let store = state.mailbox.store_ref();
        let key = mailrs_mailbox_kevy::keys::account(address);
        let original = state.mailbox.get_account_blob(address).unwrap().unwrap();
        store
            .hset(
                key.as_bytes(),
                &[(b"blob".as_slice(), b"broken".as_slice())],
            )
            .unwrap();
        assert!(state.accounts().await.unwrap().is_empty());
        assert!(state.migration_accounts().await.is_err());
        state.mailbox.delete_account(address).unwrap();
        store
            .hset(key.as_bytes(), &[(b"blob".as_slice(), original.as_bytes())])
            .unwrap();
        assert!(state.accounts().await.unwrap().is_empty());
        assert!(state.migration_accounts().await.is_err());
    }

    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    async fn independent_edits_to_the_same_account_survive() {
        use std::sync::Arc;
        use tokio::sync::Barrier;

        let state = crate::tests::fresh_state();
        let address = "edit@example.test";
        state.mailbox.insert_account(address, "{}").unwrap();
        for revision in 1..=32 {
            let gate = Arc::new(Barrier::new(2));
            let gate2 = gate.clone();
            let writer = state.clone();
            let name = format!("revision-{revision}");
            let display = name.clone();
            let update_name = tokio::spawn(async move {
                gate2.wait().await;
                writer
                    .patch_account(address, AccountPatch::DisplayName(&display))
                    .await
            });
            gate.wait().await;
            assert!(
                state
                    .patch_account(address, AccountPatch::Quota(revision))
                    .await
                    .unwrap()
            );
            assert!(update_name.await.unwrap().unwrap());
            let raw = state.mailbox.get_account_blob(address).unwrap().unwrap();
            let fields: Value = serde_json::from_str(&raw).unwrap();
            assert_eq!(fields["display_name"], name);
            assert_eq!(fields["quota_bytes"], revision);
        }
    }

    #[tokio::test]
    async fn restore_keeps_a_new_occupants_account_and_permissions() {
        let state = crate::tests::fresh_state();
        let address = "owner@example.test";
        let original = r#"{"display_name":"original","generation":1}"#;
        let replacement = r#"{"display_name":"replacement","generation":2}"#;
        assert!(
            state
                .mailbox
                .insert_account_with_permissions(address, original, Some("original permissions"))
                .unwrap()
        );
        assert!(
            state
                .patch_account(address, AccountPatch::Quota(100))
                .await
                .unwrap()
        );
        let stored: Value =
            serde_json::from_str(&state.mailbox.get_account_blob(address).unwrap().unwrap())
                .unwrap();
        assert_eq!(stored["generation"], 1);
        assert_eq!(stored["quota_bytes"], 100);
        let kept = state.record_for_restore(address).await.unwrap().unwrap();
        let record: Record = serde_json::from_str(&kept).unwrap();
        assert_eq!(
            serde_json::from_str::<Value>(&record.account).unwrap(),
            stored
        );
        assert_eq!(record.perms.as_deref(), Some("original permissions"));
        state.mailbox.delete_account(address).unwrap();
        assert!(
            state
                .mailbox
                .insert_account_with_permissions(address, replacement, Some("new permissions"))
                .unwrap()
        );
        assert!(!state.bring_back(address, Some(kept)).await.unwrap());
        assert_eq!(
            state.mailbox.get_account_blob(address).unwrap().as_deref(),
            Some(replacement)
        );
        assert_eq!(
            state
                .mailbox
                .get_permissions_blob(address)
                .unwrap()
                .as_deref(),
            Some("new permissions")
        );
        state.mailbox.delete_account(address).unwrap();
        assert!(
            !state
                .patch_account(address, AccountPatch::DisplayName("old"))
                .await
                .unwrap()
        );
        assert!(!state.exists(address).await.unwrap());
    }
}
