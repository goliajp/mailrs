//! Audited permission changes made by offline host tools.

use mailrs_mailbox_kevy::KevyMailboxStore;

/// The audit action of permissions the import grants or changes.
const PERMISSIONS_SET: &str = "account.permissions_set";

/// Write `blob` as `address`'s permissions after one audit line, actor
/// `host`, in the shared store; permissions equal to those stored are left
/// with no line. This tool makes administrators without webapi or a core
/// route, so a line that cannot be written fails the record, ungranted.
pub fn grant(
    mailbox: &KevyMailboxStore,
    audit: &mut Option<kevy_client::Connection>,
    address: &str,
    blob: &serde_json::Value,
) -> Result<(), String> {
    let old = mailbox
        .get_permissions_blob(address)
        .map_err(|e| format!("reading the stored permissions: {e}"))?;
    let old_value = old.as_deref().and_then(|j| serde_json::from_str(j).ok());
    if old_value.as_ref() == Some(blob) {
        return Ok(());
    }
    let new = blob.to_string();
    let detail = format!("{} -> {new}", old.as_deref().unwrap_or("none"));
    let now = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map_or(0, |d| d.as_secs() as i64);
    let conn = match audit {
        Some(c) => c,
        None => {
            let url = std::env::var("MAILRS_KEVY_URL")
                .map_err(|_| "MAILRS_KEVY_URL is needed to audit a permissions record")?;
            let c = kevy_client::Connection::connect(&url)
                .map_err(|e| format!("the shared store for the audit line: {e}"))?;
            audit.insert(c)
        }
    };
    if let Err(e) = mailrs_core_sidestate::families::audit::append(
        conn,
        "host",
        PERMISSIONS_SET,
        address,
        &detail,
        now,
    ) {
        *audit = None;
        return Err(format!(
            "the audit line was not written, nothing granted: {e}"
        ));
    }
    mailbox
        .upsert_permissions(address, &new)
        .map_err(|e| format!("upsert_permissions after its audit line: {e}"))
}
