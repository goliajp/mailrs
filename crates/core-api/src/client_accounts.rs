//! Account, alias, domain and permission RPCs.

use crate::client::Client;
use crate::error::ApiResult;
use crate::method;

/// An address as a query value: `&`, `=` and `+` are legal in a local part.
fn actor_param(actor: &str) -> String {
    percent_encoding::utf8_percent_encode(actor, percent_encoding::NON_ALPHANUMERIC).to_string()
}

impl Client {
    /// GET /v1/admin/accounts/{address}/effective-permissions
    pub async fn effective_permissions(
        &self,
        address: &str,
    ) -> ApiResult<method::admin::EffectivePermissionsResponse> {
        let path = format!(
            "/v1/admin/accounts/{}/effective-permissions",
            Self::enc(address)
        );
        self.get_authed(path, "effective_permissions").await
    }

    pub async fn import_account(&self, req: &method::admin::ImportAccount) -> ApiResult<()> {
        self.post_authed_json(
            method::admin::PATH_IMPORT_ACCOUNT.into(),
            req,
            "import_account",
        )
        .await
    }

    /// POST /v1/admin/accounts — create account; the core audits it as `system`
    pub async fn add_account(&self, req: &method::admin::AddAccountRequest) -> ApiResult<()> {
        self.add_account_as(req, None).await
    }

    /// POST /v1/admin/accounts — create account; the core audits it as `actor`
    pub async fn add_account_by(
        &self,
        req: &method::admin::AddAccountRequest,
        actor: &str,
    ) -> ApiResult<()> {
        self.add_account_as(req, Some(actor)).await
    }

    async fn add_account_as(
        &self,
        req: &method::admin::AddAccountRequest,
        actor: Option<&str>,
    ) -> ApiResult<()> {
        let path = match actor {
            Some(a) => format!("/v1/admin/accounts?actor={}", actor_param(a)),
            None => "/v1/admin/accounts".to_string(),
        };
        let resp = self
            .inner
            .post(self.url(&path))
            .bearer_auth(&self.auth_bearer)
            .json(req)
            .send()
            .await
            .map_err(|e| crate::client::transport("add_account", e))?;
        Self::map_status_unit(resp, "add_account").await
    }

    /// DELETE /v1/admin/accounts/{address} — the core audits it as `system`
    pub async fn remove_account(&self, address: &str) -> ApiResult<()> {
        let path = format!("/v1/admin/accounts/{}", Self::enc(address));
        self.delete_authed(path, "remove_account").await
    }

    /// DELETE /v1/admin/accounts/{address} — the core audits it as `actor`
    pub async fn remove_account_by(&self, address: &str, actor: &str) -> ApiResult<()> {
        let path = format!(
            "/v1/admin/accounts/{}?actor={}",
            Self::enc(address),
            actor_param(actor)
        );
        self.delete_authed(path, "remove_account").await
    }

    /// PUT /v1/admin/accounts/{address} — patch display_name.
    pub async fn update_account(
        &self,
        address: &str,
        req: &method::admin::UpdateAccountRequest,
    ) -> ApiResult<()> {
        let path = format!("/v1/admin/accounts/{}", Self::enc(address));
        self.put_authed_json(path, req, "update_account").await
    }

    pub async fn set_account_profile(
        &self,
        address: &str,
        req: &method::admin::AccountProfilePatch,
    ) -> ApiResult<()> {
        let path = format!("/v1/admin/accounts/{}/profile", Self::enc(address));
        self.put_authed_json(path, req, "set_account_profile").await
    }

    /// Read the public quota projection without fetching credentials.
    pub async fn get_quota(&self, address: &str) -> ApiResult<method::admin::GetQuotaResponse> {
        let path = format!("/v1/admin/accounts/{}/quota", Self::enc(address));
        self.get_authed(path, "get_quota").await
    }

    /// POST /v1/admin/accounts/{address}/quota
    pub async fn set_quota(
        &self,
        address: &str,
        req: &method::admin::SetQuotaRequest,
    ) -> ApiResult<()> {
        let path = format!("/v1/admin/accounts/{}/quota", Self::enc(address));
        self.post_authed_json(path, req, "set_quota").await
    }

    /// GET /v1/admin/accounts/{address}/send-as
    pub async fn get_send_as(&self, address: &str) -> ApiResult<method::admin::SendAsList> {
        let path = format!("/v1/admin/accounts/{}/send-as", Self::enc(address));
        self.get_authed(path, "get_send_as").await
    }

    /// PUT /v1/admin/accounts/{address}/send-as — replace the granted list.
    pub async fn set_send_as(
        &self,
        address: &str,
        req: &method::admin::SendAsList,
    ) -> ApiResult<()> {
        let path = format!("/v1/admin/accounts/{}/send-as", Self::enc(address));
        self.put_authed_json(path, req, "set_send_as").await
    }

    /// POST /v1/admin/accounts/{address}/recovery-email
    pub async fn set_recovery_email(
        &self,
        address: &str,
        req: &method::admin::UpdateRecoveryEmailRequest,
    ) -> ApiResult<()> {
        let path = format!("/v1/admin/accounts/{}/recovery-email", Self::enc(address));
        self.post_authed_json(path, req, "set_recovery_email").await
    }

    /// POST /v1/admin/accounts/{address}/password — persist a
    /// pre-hashed password. Webapi hashes locally so fastcore never
    /// sees plaintext.
    pub async fn set_account_password(
        &self,
        address: &str,
        req: &method::admin::SetPasswordRequest,
    ) -> ApiResult<method::admin::SetPasswordResponse> {
        let resp = self
            .inner
            .post(self.url(&format!(
                "/v1/admin/accounts/{}/password",
                Self::enc(address)
            )))
            .bearer_auth(&self.auth_bearer)
            .json(req)
            .send()
            .await
            .map_err(|e| crate::client::transport("set_account_password", e))?;
        Self::map_status(resp, "set_account_password").await
    }

    /// POST /v1/admin/accounts/{address}/password:clear
    pub async fn clear_account_password(
        &self,
        address: &str,
        req: &method::admin::ClearPasswordRequest,
    ) -> ApiResult<()> {
        let resp = self
            .inner
            .post(self.url(&format!(
                "/v1/admin/accounts/{}/password:clear",
                Self::enc(address)
            )))
            .bearer_auth(&self.auth_bearer)
            .json(req)
            .send()
            .await
            .map_err(|e| crate::client::transport("clear_account_password", e))?;
        Self::map_status_unit(resp, "clear_account_password").await
    }

    /// POST /v1/admin/domains
    pub async fn add_domain(&self, name: &str) -> ApiResult<()> {
        let req = method::admin::AddDomainRequest {
            name: name.to_string(),
        };
        let resp = self
            .inner
            .post(self.url("/v1/admin/domains"))
            .bearer_auth(&self.auth_bearer)
            .json(&req)
            .send()
            .await
            .map_err(|e| crate::client::transport("add_domain", e))?;
        Self::map_status_unit(resp, "add_domain").await
    }

    /// DELETE /v1/admin/domains/{name}
    pub async fn remove_domain(&self, name: &str) -> ApiResult<()> {
        let path = format!("/v1/admin/domains/{}", Self::enc(name));
        self.delete_authed(path, "remove_domain").await
    }

    /// POST /v1/admin/maintenance:quota-limits — every account's usage
    /// against the default limit; with `dry_run` false, the default is
    /// written to accounts that have no limit and are not near full
    pub async fn quota_limits(
        &self,
        dry_run: bool,
    ) -> ApiResult<method::admin::QuotaLimitsResponse> {
        let path = format!("/v1/admin/maintenance:quota-limits?dry_run={dry_run}");
        self.post_authed_no_body(path, "quota_limits").await
    }

    /// POST /v1/admin/accounts/{address}/restore — a deleted account whose
    /// purge has not run, back as it was. A refusal is a `Conflict` naming
    /// the reason and the parked maildirs there are.
    pub async fn restore_account(
        &self,
        address: &str,
        req: &method::admin::RestoreAccountRequest,
    ) -> ApiResult<method::admin::RestoreAccountResponse> {
        let resp = self
            .inner
            .post(self.url(&format!(
                "/v1/admin/accounts/{}/restore",
                Self::enc(address)
            )))
            .bearer_auth(&self.auth_bearer)
            .json(req)
            .send()
            .await
            .map_err(|e| crate::client::transport("restore_account", e))?;
        if resp.status().as_u16() != 409 {
            return Self::map_status(resp, "restore_account").await;
        }
        let body = resp.text().await.unwrap_or_default();
        Err(crate::error::CoreApiError::Conflict(format!(
            "restore_account: {body}"
        )))
    }

    /// POST /v1/admin/maintenance:account-purge — the deleted accounts whose
    /// retention period has passed, counted per store; with `dry_run` false
    /// each is removed for good and one audit row written for it. `address`
    /// narrows the pass to that one pending address.
    pub async fn account_purge(
        &self,
        dry_run: bool,
        address: Option<&str>,
    ) -> ApiResult<method::admin::AccountPurgeResponse> {
        let mut path = format!("/v1/admin/maintenance:account-purge?dry_run={dry_run}");
        if let Some(a) = address {
            // `&` and `=` are legal in a local part and end a query value
            let a = Self::enc(a).replace('&', "%26").replace('=', "%3D");
            path.push_str(&format!("&address={a}"));
        }
        self.post_authed_no_body(path, "account_purge").await
    }

    /// POST /v1/admin/maintenance:group-purge — the deleted email groups
    /// whose retention period has passed, with their team working state
    /// counted; with `dry_run` false each is removed for good and one audit
    /// row written for it. `gid` narrows the pass to that one group.
    pub async fn group_purge(
        &self,
        dry_run: bool,
        gid: Option<i64>,
    ) -> ApiResult<method::admin::GroupPurgeResponse> {
        let mut path = format!("/v1/admin/maintenance:group-purge?dry_run={dry_run}");
        if let Some(g) = gid {
            path.push_str(&format!("&gid={g}"));
        }
        self.post_authed_no_body(path, "group_purge").await
    }

    /// GET /v1/admin/maintenance:usage-drift — each account's usage
    /// counter against its maildir, and the counters of addresses that are
    /// not accounts
    pub async fn usage_drift(&self) -> ApiResult<method::admin::UsageDriftResponse> {
        self.get_authed(method::admin::PATH_USAGE_DRIFT.to_string(), "usage_drift")
            .await
    }

    /// POST /v1/admin/maintenance:usage-drift — with `dry_run` false, sets
    /// each counter to its disk figure unless it moved meanwhile, and
    /// deletes the orphan counters
    pub async fn correct_usage(
        &self,
        dry_run: bool,
    ) -> ApiResult<method::admin::UsageDriftResponse> {
        let path = format!("/v1/admin/maintenance:usage-drift?dry_run={dry_run}");
        self.post_authed_no_body(path, "correct_usage").await
    }

    /// GET /v1/admin/ownerless-threads — conversations nobody holds
    pub async fn ownerless_threads(&self) -> ApiResult<method::admin::OwnerlessThreadsResponse> {
        self.get_authed(
            "/v1/admin/ownerless-threads".to_string(),
            "ownerless_threads",
        )
        .await
    }

    /// POST /v1/admin/ownerless-threads/{thread_id}/delete — what was deleted
    pub async fn delete_ownerless_thread(
        &self,
        thread_id: &str,
    ) -> ApiResult<method::admin::OwnerlessThreadWire> {
        let path = format!(
            "/v1/admin/ownerless-threads/{}/delete",
            Self::enc(thread_id)
        );
        self.post_authed_no_body(path, "delete_ownerless_thread")
            .await
    }

    /// GET /v1/admin/accounts — list all
    pub async fn list_accounts(&self) -> ApiResult<method::admin::AccountListResponse> {
        self.get_authed("/v1/admin/accounts".to_string(), "list_accounts")
            .await
    }

    pub async fn migration_inventory(&self) -> ApiResult<method::admin::MigrationInventory> {
        self.get_authed(
            "/v1/admin/accounts?migration_inventory=true".into(),
            "migration_inventory",
        )
        .await
    }

    /// GET /v1/admin/domains — list all
    pub async fn list_domains(&self) -> ApiResult<method::admin::DomainListResponse> {
        self.get_authed("/v1/admin/domains".to_string(), "list_domains")
            .await
    }

    /// GET /v1/admin/accounts/{address}/credentials
    pub async fn get_account_with_hash(
        &self,
        address: &str,
    ) -> ApiResult<method::admin::AccountWithHashWire> {
        let path = format!("/v1/admin/accounts/{}/credentials", Self::enc(address));
        self.get_authed(path, "get_account_with_hash").await
    }

    /// Whether an existing principal is enabled, without returning its password hash.
    pub async fn login_active(&self, address: &str) -> ApiResult<bool> {
        let path = format!(
            "/v1/admin/accounts/{}/credentials?status_only=true",
            Self::enc(address)
        );
        self.get_authed(path, "login_active").await
    }

    /// Credential binding for a mailbox session. Requesting status_only also
    /// ensures an older core can only return its boolean status response.
    pub async fn login_principal(&self, address: &str) -> ApiResult<method::admin::LoginPrincipal> {
        let path = format!(
            "/v1/admin/accounts/{}/credentials?status_only=true&include_identity=true",
            Self::enc(address)
        );
        self.get_authed(path, "login_principal").await
    }

    /// Backfill an existing directory row without changing its other fields.
    pub async fn ensure_account_identity(
        &self,
        address: &str,
    ) -> ApiResult<method::admin::AccountIdentity> {
        let path = format!("/v1/admin/accounts/{}/identity", Self::enc(address));
        self.post_authed_no_body(path, "ensure_account_identity")
            .await
    }

    /// GET /v1/admin/aliases:local — every alias currently in fastcore.
    pub async fn list_local_aliases(&self) -> ApiResult<serde_json::Value> {
        self.get_authed("/v1/admin/aliases:local".to_string(), "list_local_aliases")
            .await
    }

    pub async fn migration_aliases(&self) -> ApiResult<method::admin::AliasInventory> {
        self.get_authed(
            "/v1/admin/aliases:local?migration_inventory=true".into(),
            "migration_aliases",
        )
        .await
    }

    /// POST /v1/admin/aliases:local — insert/replace one alias.
    pub async fn upsert_local_alias(&self, source: &str, target: &str) -> ApiResult<()> {
        let body = serde_json::json!({"source": source, "target": target});
        let resp = self
            .inner
            .post(self.url("/v1/admin/aliases:local"))
            .bearer_auth(&self.auth_bearer)
            .json(&body)
            .send()
            .await
            .map_err(|e| crate::client::transport("upsert_local_alias", e))?;
        Self::map_status_unit(resp, "upsert_local_alias").await
    }

    /// GET /v1/admin/recipients/{address}/deliverable
    pub async fn recipient_deliverable(&self, address: &str) -> ApiResult<bool> {
        let path = format!("/v1/admin/recipients/{}/deliverable", Self::enc(address));
        let resp: method::admin::RecipientDeliverableResponse =
            self.get_authed(path, "recipient_deliverable").await?;
        Ok(resp.deliverable)
    }

    /// DELETE /v1/admin/aliases:local/{source}
    pub async fn delete_local_alias(&self, source: &str) -> ApiResult<()> {
        let path = format!("/v1/admin/aliases:local/{}", Self::enc(source));
        self.delete_authed(path, "delete_local_alias").await
    }
}
