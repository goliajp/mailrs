//! Compare the operator's read-only review on the same delivered mail.
use super::{accounts, harness, intake};

async fn replay(base: &str, query: &str, body: &str) -> reqwest::Response {
    reqwest::Client::new()
        .post(format!(
            "{base}/v1/admin/maintenance:screening-replay?days=36500&pause_ms=0&{query}"
        ))
        .body(body.to_owned())
        .send()
        .await
        .unwrap()
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn screening_replay_reports_the_same_mail_and_recovers_from_missing_storage() {
    let ((_f, fc_url), (_p, pg_url)) = tokio::join!(
        mailrs_test_docker::kevy::kevy_server(),
        mailrs_test_docker::kevy::kevy_server()
    );
    let c = harness::start_on(&fc_url, &pg_url).await;
    let mut diffs = harness::Diffs::default();
    accounts::seed(&c, &mut diffs).await;
    assert!(diffs.0.is_empty());
    let spools = intake::Spools::new(&c);
    for msg in [intake::REPORT, intake::REPLY] {
        spools.arrive(&c, &intake::envelope(None), msg).await;
    }
    spools
        .arrive(&c, &intake::envelope(intake::held()), intake::PHISH)
        .await;
    for query in [
        "scope=all",
        "scope=newest",
        "scope=all&limit=1",
        "scope=all&skip=1",
    ] {
        let mut reports = Vec::new();
        for base in [&c.fastcore_http, &c.pg_core_http] {
            reports.push(
                replay(base, query, "")
                    .await
                    .error_for_status()
                    .unwrap()
                    .json::<serde_json::Value>()
                    .await
                    .unwrap(),
            );
        }
        assert_eq!(reports[0], reports[1], "{query}");
        match query {
            "scope=all" => {
                assert_eq!(reports[0]["clean"]["messages"], 2);
                assert_eq!(reports[0]["held"]["messages"], 1);
            }
            "scope=newest" => assert_eq!(reports[0]["clean"]["messages"], 1),
            "scope=all&limit=1" => assert_eq!(reports[0]["next_skip"], 1),
            _ => {}
        }
    }
    for (base, root) in [
        (&c.fastcore_http, &c.fastcore_state.maildir_root),
        (&c.pg_core_http, &c.pg_core_state.maildir_root),
    ] {
        let candidate = format!(
            "{}\nrule({{id='review', kind='reputation', action='score', score=1, reason='review', inspired_by='', check=function(m) return 'review' end}})",
            include_str!(concat!(
                env!("CARGO_MANIFEST_DIR"),
                "/../screening-lua/rules/policy.lua"
            ))
        );
        let reviewed = replay(base, "scope=all", &candidate)
            .await
            .error_for_status()
            .unwrap()
            .json::<serde_json::Value>()
            .await
            .unwrap();
        assert_eq!(reviewed["clean"]["by_rule"]["review"], 2);
        assert_eq!(reviewed["held"]["by_rule"]["review"], 1);
        let builtin = replay(base, "scope=all", "")
            .await
            .error_for_status()
            .unwrap()
            .json::<serde_json::Value>()
            .await
            .unwrap();
        assert!(builtin["clean"]["by_rule"]["review"].is_null());
        assert_ne!(reviewed["version"], builtin["version"]);
        assert_eq!(replay(base, "", "!invalid lua!").await.status(), 400);
        let folder = std::path::Path::new(root).join("example.test/alice");
        let offline = folder.with_extension("offline");
        std::fs::rename(&folder, &offline).unwrap();
        let unavailable = replay(base, "skip=1", "").await;
        assert_eq!(unavailable.status(), 503);
        assert_eq!(
            unavailable.json::<serde_json::Value>().await.unwrap()["next_skip"],
            1
        );
        std::fs::rename(offline, folder).unwrap();
        assert!(replay(base, "skip=1", "").await.status().is_success());
    }
}
