//! Count historical Web API override documents before migrating a side-store snapshot.
//! The old endpoint stored arbitrary JSON. These documents are evidence for review,
//! never a source of effective privileges.
use std::{collections::HashSet, io, process::ExitCode};

use kevy_client::Connection;
use serde::Serialize;
use serde_json::Value;

#[derive(Default, Serialize)]
struct Inventory {
    stored_documents: usize,
    without_mailbox: usize,
    noncanonical_address: usize,
    documents_with_grants: usize,
    documents_with_denials: usize,
    documents_with_privileged_grants: usize,
    unrecognized_documents: usize,
}

fn inspect(db: &mut Connection, owners: HashSet<String>) -> io::Result<Inventory> {
    let owners: HashSet<_> = owners.into_iter().map(|s| s.to_ascii_lowercase()).collect();
    let mut report = Inventory::default();
    for key in db.keys(b"admin:account:*:overrides")? {
        report.stored_documents += 1;
        let owner = key
            .strip_prefix(b"admin:account:")
            .and_then(|k| k.strip_suffix(b":overrides"))
            .and_then(|k| std::str::from_utf8(k).ok());
        if !owner.is_some_and(|a| owners.contains(&a.to_ascii_lowercase())) {
            report.without_mailbox += 1;
        }
        if owner.is_some_and(|a| a.bytes().any(|c| c.is_ascii_uppercase())) {
            report.noncanonical_address += 1;
        }
        let bytes = db
            .get(&key)?
            .ok_or_else(|| io::Error::other("snapshot changed during inventory"))?;
        let Some(Value::Object(doc)) = serde_json::from_slice::<Value>(&bytes).ok() else {
            report.unrecognized_documents += 1;
            continue;
        };
        let mut invalid = doc.keys().any(|k| k != "overrides" && k != "permissions");
        let (mut grants, mut denials, mut privileged) = (false, false, false);
        for field in ["overrides", "permissions"] {
            let Some(value) = doc.get(field) else {
                continue;
            };
            let Some(rows) = value.as_array() else {
                invalid = true;
                continue;
            };
            for row in rows {
                let item = if field == "permissions" {
                    row.as_str().map(|name| (name, true))
                } else {
                    row["permission"].as_str().zip(row["granted"].as_bool())
                };
                let Some((name, granted)) = item.filter(|(name, _)| !name.is_empty()) else {
                    invalid = true;
                    continue;
                };
                grants |= granted;
                denials |= !granted;
                privileged |= granted
                    && (name.starts_with("admin.")
                        || matches!(name, "*" | "internal.rpc" | "mail.read_domain"));
            }
        }
        report.documents_with_grants += usize::from(grants);
        report.documents_with_denials += usize::from(denials);
        report.documents_with_privileged_grants += usize::from(privileged);
        report.unrecognized_documents += usize::from(invalid);
    }
    Ok(report)
}

pub(super) fn host() -> ExitCode {
    let report = super::key_inventory::owners(io::stdin().lock())
        .and_then(|owners| inspect(&mut super::store()?, owners));
    match report {
        Ok(report) => {
            println!("{}", serde_json::json!(report));
            ExitCode::SUCCESS
        }
        Err(_) => {
            eprintln!("Could not read the directory or inspect the isolated override snapshot.");
            ExitCode::FAILURE
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn inventories_both_historical_shapes_without_replaying_or_exposing_them() {
        let mut db = Connection::connect("mem://override-inventory").unwrap();
        for (address, doc) in [
            (
                "A@x",
                r#"{"overrides":[{"permission":"admin.aliases","granted":true},{"permission":"mail.read","granted":false}]}"#,
            ),
            (
                "b@x",
                r#"{"permissions":["mail.read"],"unknown":"private"}"#,
            ),
            ("gone@x", "bad"),
        ] {
            db.set(
                format!("admin:account:{address}:overrides").as_bytes(),
                doc.as_bytes(),
            )
            .unwrap();
        }
        let expected = serde_json::json!({"stored_documents":3,"without_mailbox":1,"noncanonical_address":1,"documents_with_grants":2,"documents_with_denials":1,"documents_with_privileged_grants":1,"unrecognized_documents":2});
        for _ in 0..2 {
            let report =
                inspect(&mut db, HashSet::from(["a@x".to_owned(), "b@x".to_owned()])).unwrap();
            assert_eq!(serde_json::to_value(report).unwrap(), expected);
        }
    }
}
