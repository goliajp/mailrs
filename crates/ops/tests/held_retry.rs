//! The summary sent when maintenance ends, refused by every channel, is
//! tried again on the same backoff as a firing notice: 1, 5, 15 and 60
//! minutes after each refusal, then hourly; the schedule survives a
//! restart, and the first delivery ends it.

use std::sync::{Arc, Mutex};

use axum::extract::State;
use axum::http::StatusCode;
use mailrs_ops::app::App;
use mailrs_ops::clock::Clock;
use mailrs_ops::config::Config;
use mailrs_ops::store::Store;

const NOW: i64 = 1_800_000_000;
/// Maintenance runs for the first ten minutes.
const ENDS: i64 = 10;

#[derive(Default)]
struct Hook {
    refuse: bool,
    /// Summaries of a maintenance stretch received.
    summaries: usize,
}

type Shared = Arc<Mutex<Hook>>;

async fn take(State(h): State<Shared>, body: String) -> StatusCode {
    let mut h = h.lock().unwrap();
    let v: serde_json::Value = serde_json::from_str(&body).unwrap_or_default();
    if v["kind"] == "maintenance_ended" {
        h.summaries += 1;
    }
    match h.refuse {
        true => StatusCode::INTERNAL_SERVER_ERROR,
        false => StatusCode::OK,
    }
}

async fn hook() -> (String, Shared) {
    let shared: Shared = Arc::new(Mutex::new(Hook {
        refuse: true,
        summaries: 0,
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
/// which the summary was tried.
async fn cycles(app: &App, clock: &Clock, hook: &Shared, until: i64, tried: &mut Vec<i64>) {
    while clock.now() <= NOW + until {
        let before = hook.lock().unwrap().summaries;
        app.cycle().await;
        if hook.lock().unwrap().summaries > before {
            tried.push((clock.now() - NOW) / 60);
        }
        clock.advance(60);
    }
}

#[tokio::test]
async fn a_refused_summary_is_retried_on_a_backoff_across_a_restart_until_delivered() {
    let data = tempfile::tempdir().unwrap();
    let (url, h) = hook().await;
    let clock = Clock::manual(NOW);
    let mut tried = Vec::new();

    let app = open(data.path(), &url, &clock);
    // daemon_unwatched fires at once and is held until the window expires
    app.store
        .maintenance_event("start", NOW + ENDS * 60, "deploy", "test", NOW)
        .unwrap();
    cycles(&app, &clock, &h, 40 * 60, &mut tried).await;
    assert_eq!(
        tried,
        [ENDS, ENDS + 1, ENDS + 6, ENDS + 21],
        "not every cycle"
    );
    drop(app);

    // a restart in the middle of the hour's wait keeps the schedule
    let app = open(data.path(), &url, &clock);
    cycles(&app, &clock, &h, (ENDS + 81) * 60, &mut tried).await;
    assert_eq!(tried, [ENDS, ENDS + 1, ENDS + 6, ENDS + 21, ENDS + 81]);

    h.lock().unwrap().refuse = false;
    cycles(&app, &clock, &h, 300 * 60, &mut tried).await;
    assert_eq!(
        tried,
        [ENDS, ENDS + 1, ENDS + 6, ENDS + 21, ENDS + 81, ENDS + 141],
        "the first delivery ends it"
    );
}
