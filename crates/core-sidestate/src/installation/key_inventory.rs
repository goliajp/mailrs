//! Read-only, counts-only migration preflight for an isolated 2.x side-store snapshot.
use std::{collections::HashSet, io, process::ExitCode};

use kevy_client::Connection;

use crate::keys::credentials::AGENT_KEYS_PREFIX;
use serde::{Deserialize, Serialize};

#[derive(Default, Serialize)]
struct Inventory {
    accounts_in_snapshot: usize,
    records_without_mailbox: usize,
    empty_scopes: usize,
    contains_admin: usize,
    other_nonempty: usize,
    invalid_records: usize,
    invalid_indexes: usize,
    unhashed_indexes: usize,
    records_without_index: usize,
    indexes_without_record: usize,
    duplicate_target_indexes: usize,
}

#[derive(Deserialize)]
struct Record {
    identity: Option<mailrs_core_api::method::admin::AccountIdentity>,
    credential_id: Option<String>,
    id: i64,
    #[serde(default)]
    scopes: Vec<String>,
}

#[derive(Deserialize, PartialEq, Eq, Hash)]
struct Target {
    identity: Option<mailrs_core_api::method::admin::AccountIdentity>,
    credential_id: Option<String>,
    user: String,
    id: i64,
}

#[derive(Deserialize)]
struct Accounts {
    items: Vec<Account>,
}

#[derive(Deserialize)]
struct Account {
    address: String,
}

pub(super) fn owners(input: impl io::Read) -> io::Result<HashSet<String>> {
    let list: Accounts = serde_json::from_reader(input)?;
    let mut owners = HashSet::new();
    for account in list.items {
        if account.address.is_empty() || !owners.insert(account.address) {
            return Err(io::Error::other("invalid mailbox directory snapshot"));
        }
    }
    Ok(owners)
}

fn inspect(db: &mut Connection, owners: &HashSet<String>) -> io::Result<Inventory> {
    let mut report = Inventory {
        accounts_in_snapshot: owners.len(),
        ..Inventory::default()
    };
    let mut records = HashSet::new();
    let mut targets = HashSet::new();
    for key in db.keys(format!("{AGENT_KEYS_PREFIX}*").as_bytes())? {
        let owner = key
            .strip_prefix(AGENT_KEYS_PREFIX.as_bytes())
            .unwrap_or_default();
        if owner.starts_with(b"counter:") || owner.starts_with(b"last_used:") {
            continue;
        }
        let fields = db.hgetall(&key)?;
        for pair in fields.chunks_exact(2) {
            let row = serde_json::from_slice::<Record>(&pair[1]).ok();
            let user = std::str::from_utf8(owner).ok().filter(|s| !s.is_empty());
            let Some((row, user)) = row.zip(user).filter(|(r, _)| {
                r.id > 0
                    && r.id.to_string().as_bytes() == pair[0]
                    && r.scopes.iter().all(|s| !s.is_empty())
            }) else {
                report.invalid_records += 1;
                continue;
            };
            if !owners.contains(user) {
                report.records_without_mailbox += 1;
            }
            records.insert(Target {
                identity: row.identity,
                credential_id: row.credential_id,
                user: user.to_owned(),
                id: row.id,
            });
            if row.scopes.is_empty() {
                report.empty_scopes += 1;
            } else if row.scopes.iter().any(|s| s == "admin") {
                report.contains_admin += 1;
            } else {
                report.other_nonempty += 1;
            }
        }
    }
    for key in db.keys(b"agent:key:secret:*")? {
        let name = key.strip_prefix(b"agent:key:secret:").unwrap_or_default();
        if let Some(hash) = name.strip_prefix(b"h:") {
            if hash.len() != 64
                || !hash
                    .iter()
                    .all(|b| b.is_ascii_hexdigit() && !b.is_ascii_uppercase())
            {
                report.invalid_indexes += 1;
                continue;
            }
        } else {
            report.unhashed_indexes += 1;
        }
        let value = db.get(&key)?;
        let target = value
            .as_deref()
            .and_then(|v| serde_json::from_slice::<Target>(v).ok());
        let Some(target) = target.filter(|t| !t.user.is_empty() && t.id > 0) else {
            report.invalid_indexes += 1;
            continue;
        };
        if !records.contains(&target) {
            report.indexes_without_record += 1;
        }
        if !targets.insert(target) {
            report.duplicate_target_indexes += 1;
        }
    }
    report.records_without_index = records.difference(&targets).count();
    Ok(report)
}

pub fn host_inventory() -> ExitCode {
    let report =
        owners(io::stdin().lock()).and_then(|owners| inspect(&mut super::store()?, &owners));
    match report {
        Ok(report) => {
            println!("{}", serde_json::json!(report));
            ExitCode::SUCCESS
        }
        Err(_) => {
            // A legacy index name can contain a bearer secret. Never echo a store error.
            eprintln!(
                "Could not read the mailbox directory JSON or inventory the isolated side-store snapshot."
            );
            ExitCode::FAILURE
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::keys::credentials::{agent_keys_counter_key, agent_keys_key};

    #[tokio::test]
    async fn inventory_counts_missing_and_duplicate_bindings_without_identifiers() {
        let (_server, url) = mailrs_test_docker::kevy::kevy_server().await;
        let mut db = Connection::connect(&url).unwrap();
        db.hset(
            agent_keys_key("a@x").as_bytes(),
            &[
                (b"1", br#"{"id":1,"scopes":["admin"]}"#),
                (b"2", br#"{"id":2,"scopes":[]}"#),
                (b"3", b"{}"),
            ],
        )
        .unwrap();
        db.set(agent_keys_counter_key("a@x").as_bytes(), b"3")
            .unwrap();
        let index = format!("agent:key:secret:h:{}", "a".repeat(64));
        db.set(index.as_bytes(), br#"{"id":1,"user":"a@x"}"#)
            .unwrap();
        db.set(
            b"agent:key:secret:mk_before_hashing",
            br#"{"id":1,"user":"a@x"}"#,
        )
        .unwrap();
        db.set(b"agent:key:secret:mk_orphan", br#"{"id":4,"user":"a@x"}"#)
            .unwrap();
        db.set(b"agent:key:secret:h:broken", b"3").unwrap();
        db.hset(
            agent_keys_key("b@x").as_bytes(),
            &[(b"1", br#"{"id":1,"scopes":["mail:read"]}"#)],
        )
        .unwrap();
        // A restored index can name the right mailbox and row but a different credential.
        let mismatched = format!("agent:key:secret:h:{}", "b".repeat(64));
        db.set(
            mismatched.as_bytes(),
            br#"{"user":"b@x","id":1,"credential_id":"29fa6d16-6b6b-413f-94c8-2a224581533f"}"#,
        )
        .unwrap();
        let expected = serde_json::json!({
            "accounts_in_snapshot": 1, "records_without_mailbox": 2,
            "empty_scopes": 1, "contains_admin": 1, "other_nonempty": 1,
            "invalid_records": 1, "invalid_indexes": 1, "unhashed_indexes": 2,
            "records_without_index": 2, "indexes_without_record": 2, "duplicate_target_indexes": 1,
        });
        let accounts = owners(br#"{"items":[{"address":"b@x"}]}"#.as_slice()).unwrap();
        for _ in 0..2 {
            assert_eq!(
                serde_json::json!(inspect(&mut db, &accounts).unwrap()),
                expected
            );
        }
    }
}
