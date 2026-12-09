//! A rule notified once per firing (`daemon_unwatched` here: no heartbeat
//! URL, so it holds from the first cycle) is sent exactly once: when the
//! daemon starts with it already holding, and not again when the daemon
//! restarts on the same store with it still holding. An alert that fired
//! while no channel was configured reached nobody, so it is sent once the
//! first channel is there, and then not again.

mod common;

use std::sync::Arc;

use mailrs_ops::app::App;
use mailrs_ops::clock::Clock;
use mailrs_ops::config::Config;
use mailrs_ops::store::Store;

const NOW: i64 = 1_800_000_000;

fn open(data: &std::path::Path, hook: Option<&str>, clock: &Clock) -> Arc<App> {
    let mut cfg = Config::for_tests(data.to_path_buf());
    cfg.webhook_url = hook.map(str::to_string);
    cfg.group_secs = 0;
    assert!(cfg.heartbeat_url.is_none());
    App::open(
        cfg,
        clock.clone(),
        Store::open(&data.join("ops.sqlite")).unwrap(),
    )
    .unwrap()
}

/// Firing notices of `daemon_unwatched` the receiver got.
fn unwatched(inbox: &common::Inbox) -> usize {
    common::alerts(inbox)
        .iter()
        .flat_map(common::rules_in)
        .filter(|(rule, state)| rule == "daemon_unwatched" && state == "firing")
        .count()
}

#[tokio::test]
async fn a_rule_holding_at_start_is_sent_once_and_not_again_after_a_restart() {
    let data = tempfile::tempdir().unwrap();
    let (hook, inbox) = common::receiver().await;
    let clock = Clock::manual(NOW);

    let app = open(data.path(), Some(&hook), &clock);
    app.cycle().await;
    clock.advance(60);
    app.cycle().await;
    assert_eq!(unwatched(&inbox), 1);
    drop(app);

    clock.advance(60);
    let app = open(data.path(), Some(&hook), &clock);
    app.cycle().await;
    clock.advance(60);
    app.cycle().await;
    assert_eq!(unwatched(&inbox), 1, "sent again after a restart");
}

#[tokio::test]
async fn an_alert_fired_with_no_channel_is_sent_once_the_first_channel_exists() {
    let data = tempfile::tempdir().unwrap();
    let (hook, inbox) = common::receiver().await;
    let clock = Clock::manual(NOW);

    let app = open(data.path(), None, &clock);
    app.cycle().await;
    let history = app.history(0, 100).unwrap();
    assert!(
        history["notifications"]
            .as_array()
            .unwrap()
            .iter()
            .any(|n| n["result"] == "no channel enabled: not sent"),
        "{history}"
    );
    drop(app);

    clock.advance(86_400);
    let app = open(data.path(), Some(&hook), &clock);
    app.cycle().await;
    assert_eq!(unwatched(&inbox), 1, "never sent once a channel existed");
    clock.advance(60);
    app.cycle().await;
    drop(app);

    clock.advance(60);
    let app = open(data.path(), Some(&hook), &clock);
    app.cycle().await;
    assert_eq!(unwatched(&inbox), 1, "sent again after a restart");
}
