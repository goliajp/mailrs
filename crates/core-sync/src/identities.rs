//! Assign V3 IDs on a quiescent, upgraded source before transferring it.
use mailrs_core_api::{client::Client, method::admin::AccountIdentity};
use std::collections::HashSet;

pub async fn backfill_identities(client: &Client, dry_run: bool) -> Result<String, String> {
    let rows = client
        .migration_inventory()
        .await
        .map_err(|e| e.to_string())?
        .accounts;
    let mut principals = HashSet::new();
    let mut mailboxes = HashSet::new();
    let mut record = |identity: AccountIdentity| {
        if !principals.insert(identity.principal_id) || !mailboxes.insert(identity.mailbox_id) {
            return Err("duplicate account identity in directory".to_string());
        }
        Ok(())
    };
    let mut pending = Vec::new();
    for row in &rows {
        match row.identity {
            Some(identity) => record(identity)?,
            None => pending.push(&row.address),
        }
    }
    let mut assigned = 0;
    if !dry_run {
        for address in &pending {
            let identity = client
                .ensure_account_identity(address)
                .await
                .map_err(|e| format!("after {assigned} assignments: {e}"))?;
            record(identity)?;
            assigned += 1;
        }
    }
    Ok(format!(
        "listed_accounts={} previously_mapped={} unmapped_before={} assigned={assigned}",
        rows.len(),
        rows.len() - pending.len(),
        pending.len()
    ))
}

/// Check both directories before copying the first password, alias or message.
/// Source and destination must stay quiescent for the duration of a migration.
pub(crate) fn check_transfer(
    source: &[mailrs_core_api::method::admin::AccountWire],
    destination: &[mailrs_core_api::method::admin::AccountWire],
) -> Result<(), mailrs_core_api::error::CoreApiError> {
    use mailrs_core_api::error::CoreApiError;
    use std::collections::HashMap;
    let mut addresses = HashMap::new();
    let mut users = HashMap::new();
    let mut resources = HashMap::new();
    for row in source {
        if !row.active {
            return Err(CoreApiError::Conflict(format!(
                "inactive source account {} requires reconciliation",
                row.address
            )));
        }
    }
    for rows in [destination, source] {
        let mut listed = HashSet::new();
        for row in rows {
            let address = row.address.as_str();
            if !listed.insert(address) {
                return Err(CoreApiError::Conflict(format!(
                    "duplicate account {address}"
                )));
            }
            let id = row.identity.ok_or_else(|| CoreApiError::Conflict(format!(
                "account {address} requires an identity; reconcile the directory and run --backfill-identities"
            )))?;
            if addresses.insert(address, id).is_some_and(|old| old != id)
                || users
                    .insert(id.principal_id, address)
                    .is_some_and(|old| old != address)
                || resources
                    .insert(id.mailbox_id, address)
                    .is_some_and(|old| old != address)
            {
                return Err(CoreApiError::Conflict(format!(
                    "directory identity conflict for {address}"
                )));
            }
        }
    }
    Ok(())
}
