//! Plan routing changes before writing any account on a quiescent destination.
use mailrs_core_api::{
    client::Client,
    error::CoreApiError,
    method::admin::{AccountWire, MigrationAlias},
};
use std::collections::{BTreeMap, HashSet};

pub(super) struct AliasPlan {
    pub missing: Vec<MigrationAlias>,
    pub source_count: u64,
    pub destination_only: u64,
}

fn routes(
    rows: Vec<MigrationAlias>,
    accounts: &HashSet<String>,
) -> Result<BTreeMap<String, MigrationAlias>, CoreApiError> {
    let mut routes = BTreeMap::new();
    for row in rows {
        let source = row.source.to_ascii_lowercase();
        if !row.active
            || row.alias_type != "alias"
            || source.trim().is_empty()
            || row.target.trim().is_empty()
        {
            return Err(CoreApiError::Conflict(format!(
                "alias {source} requires migration review"
            )));
        }
        if accounts.contains(&source) && !row.source.eq_ignore_ascii_case(&row.target) {
            return Err(CoreApiError::Conflict(format!(
                "alias overlaps mailbox {source}"
            )));
        }
        if routes.insert(source.clone(), row).is_some() {
            return Err(CoreApiError::Conflict(format!(
                "multiple alias routes for {source}"
            )));
        }
    }
    Ok(routes)
}

pub(super) async fn transfer_plan(
    src: &Client,
    dst: &Client,
    source_accounts: &[AccountWire],
    dest_accounts: &[AccountWire],
) -> Result<AliasPlan, CoreApiError> {
    let accounts = source_accounts
        .iter()
        .chain(dest_accounts)
        .map(|a| a.address.to_ascii_lowercase())
        .collect();
    let source = routes(src.migration_aliases().await?.aliases, &accounts)?;
    let mut destination = routes(dst.migration_aliases().await?.aliases, &accounts)?;
    let source_count = source.len() as u64;
    let mut missing = Vec::new();
    for (address, route) in source {
        match destination.remove(&address) {
            None => missing.push(route),
            Some(existing)
                if existing.source == route.source && existing.target == route.target => {}
            Some(_) => {
                return Err(CoreApiError::Conflict(format!(
                    "alias route differs for {address}"
                )));
            }
        }
    }
    Ok(AliasPlan {
        missing,
        source_count,
        destination_only: destination.len() as u64,
    })
}
