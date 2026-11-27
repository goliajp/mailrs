use super::{accounts, harness, intake};

async fn rescan(base: &str, query: &str) -> serde_json::Value {
    reqwest::Client::new()
        .post(format!(
            "{base}/v1/admin/maintenance:fraud-rescan?pause_ms=0&{query}"
        ))
        .send()
        .await
        .unwrap()
        .error_for_status()
        .unwrap()
        .json()
        .await
        .unwrap()
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn historical_fraud_actions_match_on_both_cores() {
    let c = harness::start_on("mem://historical-fraud-kevy", "mem://historical-fraud-pg").await;
    let mut diff = harness::Diffs::default();
    accounts::seed(&c, &mut diff).await;
    assert!(diff.0.is_empty());
    let spools = intake::Spools::new(&c);
    let clean = String::from_utf8(intake::REPORT.to_vec())
        .unwrap()
        .replace("carol@outside.example", "carol@lunch-partner.co.jp");
    spools
        .arrive(&c, &intake::envelope(intake::held()), clean.as_bytes())
        .await;
    let brand = b"From: Netflix <a@nowhere.invalid>\r\nTo: alice@example.test\r\nMessage-ID: <brand@nowhere.invalid>\r\nSubject: Notice\r\n\r\nMail handling test.\r\n";
    spools.arrive(&c, &intake::envelope(None), brand).await;
    for (query, field, count) in [
        ("action=hold", "releasable", 1),
        ("action=hold", "held", 0),
        ("action=hold&dry_run=false", "released", 1),
        ("action=hold", "releasable", 0),
        ("action=junk&dry_run=false", "moved_to_junk", 1),
        ("action=junk&dry_run=false", "already_junk", 1),
        ("action=delete", "deleted", 0),
        ("action=delete&dry_run=false", "deleted", 1),
        ("action=delete&dry_run=false", "threads_walked", 1),
    ] {
        let (fc, pg) = tokio::join!(
            rescan(&c.fastcore_http, query),
            rescan(&c.pg_core_http, query)
        );
        assert_eq!(fc, pg, "{query}");
        assert_eq!(pg["verdict_failed"], 0, "{query}: {pg}");
        assert_eq!(pg[field], count, "{query}: {pg}");
        if field == "released" {
            assert_eq!(pg["held"], 1, "{pg}");
        }
    }

    // A deleted thread drops out of the next page. Two one-thread pages
    // must remove both flagged threads without skipping the second.
    for n in [1, 2] {
        let raw = std::str::from_utf8(brand)
            .unwrap()
            .replace("brand@nowhere.invalid", &format!("a{n}@nowhere.invalid"))
            .replace("Subject: Notice", &format!("Subject: Notice {n}"));
        spools
            .arrive(&c, &intake::envelope(None), raw.as_bytes())
            .await;
    }
    for base in [&c.fastcore_http, &c.pg_core_http] {
        let mut skip = 0;
        let mut deleted = 0;
        for _ in 0..3 {
            let page = rescan(
                base,
                &format!("action=delete&dry_run=false&limit=1&skip={skip}"),
            )
            .await;
            deleted += page["deleted"].as_u64().unwrap();
            skip = page["next_skip"].as_u64().unwrap();
            if page["done"] == true {
                break;
            }
        }
        assert_eq!(deleted, 2);
    }
    // The remaining conversation survives an unavailable Maildir and can
    // be judged again when storage comes back.
    for (base, root) in [
        (&c.fastcore_http, &c.fastcore_state.maildir_root),
        (&c.pg_core_http, &c.pg_core_state.maildir_root),
    ] {
        let folder = std::path::Path::new(root).join("example.test/alice");
        let offline = folder.with_extension("offline");
        std::fs::rename(&folder, &offline).unwrap();
        let failed = rescan(base, "action=delete&dry_run=false").await;
        assert_eq!(failed["verdict_failed"], 1, "{failed}");
        assert_eq!(failed["deleted"], 0);
        std::fs::rename(offline, folder).unwrap();
        let recovered = rescan(base, "action=hold").await;
        assert_eq!(recovered["verdict_failed"], 0);
        assert_eq!(recovered["threads_walked"], 1);
        let invalid = reqwest::Client::new()
            .post(format!(
                "{base}/v1/admin/maintenance:fraud-rescan?candidate=invalid&dry_run=false"
            ))
            .send()
            .await
            .unwrap();
        assert_eq!(invalid.status(), 400);
    }
}
