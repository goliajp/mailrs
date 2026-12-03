//! Competing and interrupted operator decisions through both core implementations.
use mailrs_intake::rejudge::RejudgeStore;
use serde_json::json;
use std::sync::Arc;

use super::harness;

async fn check<S: RejudgeStore + Send + Sync + 'static>(store: Arc<S>, core_url: &str) {
    let seed = store.clone();
    tokio::task::spawn_blocking(move || {
        let pending = br#"{"at":1,"released_at":0,"pending":true,"would_hold":3}"#;
        for observation in ["racing", "interrupted"] {
            seed.state_hset("rejudge:batches", observation, pending)
                .unwrap();
        }
        // The worker persisted its choice, then vanished before marking the
        // batch complete. A replacement can resume only the chosen action.
        let _guard = seed.try_batch_guard("interrupted").unwrap().unwrap();
        assert!(seed.try_batch_guard("interrupted").unwrap().is_none());
        assert!(
            seed.state_hset_if_absent(
                "rejudge:decisions",
                "interrupted",
                r#"{"actor":"original","decision":"confirm"}"#
            )
            .unwrap()
        );
    })
    .await
    .unwrap();

    let http = reqwest::Client::new();
    let batch_url = format!("{core_url}/v1/admin/rejudge-batches");
    let list = http
        .get(&batch_url)
        .send()
        .await
        .unwrap()
        .json::<serde_json::Value>()
        .await
        .unwrap();
    let interrupted = list["items"]
        .as_array()
        .unwrap()
        .iter()
        .find(|b| b["observation"] == "interrupted")
        .unwrap();
    assert_eq!(interrupted["pending_decision"], "confirm");
    let post = |obs: &str, op: &str| {
        http.post(format!("{core_url}/v1/admin/rejudge-batches/{obs}/{op}"))
            .json(&json!({"actor":"installation-operator"}))
            .send()
    };
    let (confirm, discard) = tokio::join!(post("racing", "confirm"), post("racing", "discard"));
    let mut statuses = [
        confirm.unwrap().status().as_u16(),
        discard.unwrap().status().as_u16(),
    ];
    statuses.sort_unstable();
    assert_eq!(statuses, [200, 409]);
    assert_eq!(post("interrupted", "discard").await.unwrap().status(), 409);
    assert_eq!(post("interrupted", "confirm").await.unwrap().status(), 200);
    assert_eq!(post("interrupted", "confirm").await.unwrap().status(), 409);
    let (one, two) = tokio::join!(
        post("interrupted", "release"),
        post("interrupted", "release")
    );
    let mut statuses = [
        one.unwrap().status().as_u16(),
        two.unwrap().status().as_u16(),
    ];
    statuses.sort_unstable();
    assert_eq!(statuses, [200, 409]);
    tokio::task::spawn_blocking(move || {
        let raw = store
            .state_hget("rejudge:decisions", "interrupted")
            .unwrap()
            .unwrap();
        assert_eq!(
            serde_json::from_slice::<serde_json::Value>(&raw).unwrap(),
            json!({"actor":"original","decision":"confirm"})
        );
    })
    .await
    .unwrap();
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn competing_and_interrupted_recall_decisions() {
    let cores = harness::start_on("mem://recall-claims-fastcore", "mem://recall-claims-sql").await;
    check(cores.fastcore_state.clone(), &cores.fastcore_http).await;
    check(Arc::new(cores.pg_core_state.pg_core()), &cores.pg_core_http).await;
}
