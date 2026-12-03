//! Compare legacy routing hints with the authoritative directory on an isolated snapshot.
use std::{collections::BTreeMap, io, process::ExitCode};

use kevy_client::Connection;
use mailrs_core_api::method::admin::AliasWire;
use serde::{Deserialize, Serialize};

#[derive(Deserialize)]
struct Directory {
    items: Vec<Route>,
}

#[derive(Deserialize, Serialize)]
struct Route {
    source_address: String,
    target_address: String,
}

#[derive(Default, Serialize)]
struct Review {
    matching: usize,
    inactive: usize,
    invalid: usize,
    requires_review: Vec<Route>,
}

fn inspect(db: &mut Connection, directory: Directory) -> io::Result<Review> {
    let mut current = BTreeMap::new();
    for row in directory.items {
        if row.source_address.is_empty()
            || row.target_address.is_empty()
            || current
                .insert(row.source_address, row.target_address)
                .is_some()
        {
            return Err(io::Error::other("invalid canonical directory"));
        }
    }
    let mut report = Review::default();
    let entries = db.hgetall(b"admin:aliases")?;
    for pair in entries.chunks_exact(2) {
        match serde_json::from_slice::<AliasWire>(&pair[1]) {
            Ok(row) if !row.active => report.inactive += 1,
            Ok(row) if !row.source_address.is_empty() && !row.target_address.is_empty() => {
                if current.get(&row.source_address) == Some(&row.target_address) {
                    report.matching += 1;
                } else {
                    report.requires_review.push(Route {
                        source_address: row.source_address,
                        target_address: row.target_address,
                    });
                }
            }
            _ => report.invalid += 1,
        }
    }
    report.requires_review.sort_by(|a, b| {
        (&a.source_address, &a.target_address).cmp(&(&b.source_address, &b.target_address))
    });
    Ok(report)
}

pub(super) fn host() -> ExitCode {
    let result = serde_json::from_reader(io::stdin().lock())
        .map_err(io::Error::from)
        .and_then(|directory| inspect(&mut super::store()?, directory));
    match result {
        Ok(report) => {
            println!("{}", serde_json::json!(report));
            ExitCode::SUCCESS
        }
        Err(_) => {
            eprintln!("Could not read the canonical alias listing or legacy snapshot.");
            ExitCode::FAILURE
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[tokio::test]
    async fn reviewing_stale_routes_preserves_both_stores() {
        let (_server, url) = mailrs_test_docker::kevy::kevy_server().await;
        let mut db = Connection::connect(&url).unwrap();
        for (id, source, active) in [
            (1, "same@x", true),
            (2, "changed@x", true),
            (3, "deleted@x", true),
            (4, "off@x", false),
        ] {
            let alias = AliasWire {
                id,
                source_address: source.into(),
                target_address: "old@x".into(),
                domain: "x".into(),
                alias_type: "alias".into(),
                active,
                created_at: 0,
            };
            db.hset(
                b"admin:aliases",
                &[(
                    id.to_string().as_bytes(),
                    serde_json::to_vec(&alias).unwrap().as_slice(),
                )],
            )
            .unwrap();
        }
        db.hset(b"admin:aliases", &[(b"5", b"{}")]).unwrap();
        let before = db.hgetall(b"admin:aliases").unwrap();
        for _ in 0..2 {
            let directory = serde_json::from_str(r#"{"items":[{"source_address":"changed@x","target_address":"new@x"},{"source_address":"same@x","target_address":"old@x"}]}"#).unwrap();
            let report = inspect(&mut db, directory).unwrap();
            assert_eq!(
                (report.matching, report.inactive, report.invalid),
                (1, 1, 1)
            );
            assert_eq!(
                report
                    .requires_review
                    .iter()
                    .map(|r| r.source_address.as_str())
                    .collect::<Vec<_>>(),
                ["changed@x", "deleted@x"]
            );
        }
        assert_eq!(db.hgetall(b"admin:aliases").unwrap(), before);
    }
}
