//! Page through the same legacy corpus with a real mailbox on each core.
use mailrs_triage::spam::{self, Corpus};

use super::{accounts, harness, intake};

async fn page(base: &str, query: &str) -> serde_json::Value {
    reqwest::Client::new()
        .post(format!(
            "{base}/v1/admin/maintenance:bayes-rebuild-v2?{query}"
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
async fn rebuilding_the_classifier_reads_each_mailbox_and_resumes_on_both_cores() {
    let ((_fc_store, fc_url), (_pg_store, pg_url)) = tokio::join!(
        mailrs_test_docker::kevy::kevy_server(),
        mailrs_test_docker::kevy::kevy_server()
    );
    let cores = harness::start_on(&fc_url, &pg_url).await;
    let mut diffs = harness::Diffs::default();
    accounts::seed(&cores, &mut diffs).await;
    assert!(diffs.0.is_empty());
    let spools = intake::Spools::new(&cores);
    spools
        .arrive(&cores, &intake::envelope(None), intake::REPORT)
        .await;
    spools
        .arrive(&cores, &intake::envelope(intake::held()), intake::PHISH)
        .await;
    for (router, url) in [
        (&cores.fastcore_http, fc_url),
        (&cores.pg_core_http, pg_url),
    ] {
        let mut c = kevy_client::Connection::connect(&url).unwrap();
        let tid = "q1@outside.example";
        c.sadd(
            spam::keys(Corpus::Legacy).corpus_ham,
            &[tid.as_bytes(), b"orphan"],
        )
        .unwrap();
        let dry = page(router, "reset=true").await;
        assert_eq!(dry["ham"], 1);
        assert_eq!(dry["spam_from_hold"], 1);
        assert_eq!(dry["no_owner"], 1);
        assert!(dry["reset_cleared"].is_null());
        assert_eq!(spam::trained_as_spam(&mut c, Corpus::V2, tid), None);
        let first = page(router, "dry_run=false&reset=true&limit=1").await;
        assert_eq!(first["no_owner"], 1);
        assert_eq!(first["next_skip"], 1);
        assert_eq!(first["done"], false);
        for _ in 0..2 {
            let last = page(router, "dry_run=false&reset=true&skip=1&limit=2").await;
            assert_eq!(last["ham"], 1);
            assert_eq!(last["done"], true);
            assert_eq!(last["spam_from_hold"], 1);
            assert_eq!(
                spam::trained_as_spam(&mut c, Corpus::V2, "p1@outside.example"),
                Some(true)
            );
            assert!(last["reset_cleared"].is_null());
            assert_eq!(spam::trained_as_spam(&mut c, Corpus::V2, tid), Some(false));
        }
        assert_eq!(
            c.hget(spam::keys(Corpus::V2).meta, b"ham_msgs")
                .unwrap()
                .as_deref(),
            Some(b"1".as_slice())
        );
    }
}
