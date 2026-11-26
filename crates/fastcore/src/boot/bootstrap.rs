//! First administrator setup on the host that owns the mailbox volume.

use std::error::Error;
use std::path::Path;
use std::sync::Arc;

use kevy_embedded::Store;
use mailrs_core_api::method::admin::{AccountWire, EffectivePermissionsResponse};
use mailrs_mailbox_kevy::KevyMailboxStore;
use serde_json::Value;

/// Promote one existing, active account while the core is stopped. The embedded
/// store's exclusive lock spans the administrator check, audit and update.
pub fn bootstrap_admin(address: &str) -> Result<(), Box<dyn Error>> {
    let dir =
        std::env::var("MAILRS_KEVY_DATA_DIR").unwrap_or_else(|_| "/data/kevy-fastcore".into());
    if !Path::new(&dir).is_dir() {
        return Err(
            "create the mailbox on this installation before setting up its administrator".into(),
        );
    }
    let store = Store::open(super::store::kevy_config(&dir))?;
    if !super::store::report_boot(&store) {
        return Err(
            "mailbox recovery reported damage; check the store before changing permissions".into(),
        );
    }
    let mailbox = KevyMailboxStore::new(Arc::new(store));
    let account = mailbox
        .get_account_blob(address)?
        .ok_or("mailbox does not exist")?;
    let account: AccountWire = serde_json::from_str(&account)?;
    if !account.active || account.address != address {
        return Err("select an active mailbox with this exact address".into());
    }
    let raw = mailbox
        .get_permissions_blob(address)?
        .ok_or("mailbox permissions are missing")?;
    let current: EffectivePermissionsResponse = serde_json::from_str(&raw)?;
    if current.address != address {
        return Err("mailbox permissions refer to a different address".into());
    }
    if current.is_super {
        return Ok(());
    }
    mailbox.ensure_admin_indexes();
    let accounts = mailbox.list_account_addresses()?;
    if !accounts.iter().any(|a| a == address) {
        return Err("the mailbox is absent from the account directory".into());
    }
    for other in accounts {
        if let Some(perms) = mailbox.get_permissions_blob(&other)?
            && serde_json::from_str::<Value>(&perms)?["is_super"] == true
        {
            return Err("this installation already has an administrator".into());
        }
    }
    // Preserve extension fields as well as group memberships and send-as.
    let mut permissions: Value = serde_json::from_str(&raw)?;
    permissions["is_super"] = Value::Bool(true);
    crate::host_permissions::grant(&mailbox, &mut None, address, &permissions)?;
    Ok(())
}
