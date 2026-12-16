//! A firing notice that every channel refused is tried again, 1, 5, 15 and
//! 60 minutes after each failure and hourly after that, never every cycle;
//! the schedule survives a restart, and the first delivery ends it.

use std::sync::{Arc, Mutex};

use axum::extract::State;
use axum::http::StatusCode;
use mailrs_ops::app::App;
use mailrs_ops::clock::Clock;
use mailrs_ops::config::Config;
use mailrs_ops::store::Store;

const NOW: i64 = 1_800_000_000;

#[derive(Default)]
struct Hook {
    refuse: bool,
    /// Bodies of the alert messages that named the firing rule.
    tries: usize,
}

type Shared = Arc<Mutex<Hook>>;

async fn take(State(h): State<Shared>, body: String) -> StatusCode {
    let mut h = h.lock().unwrap();
    let v: serde_json::Value = serde_json::from_str(&body).unwrap_or_default();
    let names_it = v["alerts"].as_array().is_some_and(|a| {
        a.iter()
            .any(|x| x["rule"] == "daemon_unwatched" && x["state"] == "firing")
    });
    if names_it {
        h.tries += 1;
    }
    match h.refuse {
        true => StatusCode::INTERNAL_SERVER_ERROR,
        false => StatusCode::OK,
    }
}

async fn hook() -> (String, Shared) {
    let shared: Shared = Arc::new(Mutex::new(Hook {
        refuse: true,
        tries: 0,
    }));
    let app = axum::Router::new()
        .route("/", axum::routing::post(take))
        .with_state(shared.clone());
    let l = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let addr = l.local_addr().unwrap();
    tokio::spawn(async move { axum::serve(l, app).await });
    (format!("http://{addr}/"), shared)
}

fn open(data: &std::path::Path, url: &str, clock: &Clock) -> Arc<App> {
    let mut cfg = Config::for_tests(data.to_path_buf());
    cfg.webhook_url = Some(url.to_string());
    cfg.group_secs = 0;
    cfg.max_per_hour = 1000;
    App::open(
        cfg,
        clock.clone(),
        Store::open(&data.join("ops.sqlite")).unwrap(),
    )
    .unwrap()
}

/// Cycle once a minute until `until`; the minutes (from the start) at
/// which the firing notice was tried.
async fn cycles(app: &App, clock: &Clock, hook: &Shared, until: i64, tried: &mut Vec<i64>) {
    while clock.now() <= NOW + until {
        let before = hook.lock().unwrap().tries;
        app.cycle().await;
        if hook.lock().unwrap().tries > before {
            tried.push((clock.now() - NOW) / 60);
        }
        clock.advance(60);
    }
}

#[tokio::test]
async fn a_refused_firing_is_retried_on_a_backoff_across_a_restart_until_delivered() {
    let data = tempfile::tempdir().unwrap();
    let (url, h) = hook().await;
    let clock = Clock::manual(NOW);
    let mut tried = Vec::new();

    let app = open(data.path(), &url, &clock);
    cycles(&app, &clock, &h, 30 * 60, &mut tried).await;
    assert_eq!(tried, [0, 1, 6, 21], "not every cycle");
    drop(app);

    // a restart in the middle of the hour's wait keeps the schedule
    let app = open(data.path(), &url, &clock);
    cycles(&app, &clock, &h, 81 * 60, &mut tried).await;
    assert_eq!(tried, [0, 1, 6, 21, 81]);

    h.lock().unwrap().refuse = false;
    cycles(&app, &clock, &h, 300 * 60, &mut tried).await;
    assert_eq!(tried, [0, 1, 6, 21, 81, 141], "the first delivery ends it");
}
