//! Assign V3 IDs on a quiescent, upgraded source before transferring it.
use mailrs_core_api::{client::Client, method::admin::AccountIdentity};
use std::collections::HashSet;

pub async fn backfill_identities(client: &Client, dry_run: bool) -> Result<String, String> {
    let rows = client
        .list_accounts()
        .await
        .map_err(|e| e.to_string())?
        .items;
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
