//! Performance regression gates.
//!
//! Each test runs a hot path a fixed number of iterations and asserts the
//! median elapsed time is under a documented budget. Budgets are measured
//! on the benchmark machine mini3 under its bench lock.
//!
//! Run `cargo bench -p mailrs-dav` for the full timing detail; perf_gate
//! is the cheap version that fails CI on regression.
//!
//! See [BUDGETS.md](../BUDGETS.md) for budget derivation and re-measurement
//! protocol.
//!
//! Release only: `scripts/perf-gates.sh` runs these in the profile the budgets
//! were measured in. A debug build on another machine measures that machine.
#![cfg(not(debug_assertions))]

use std::hint::black_box;
use std::time::{Duration, Instant};

use mailrs_dav::caldav::{calendar_propfind, calendar_report};
use mailrs_dav::fixtures::{EXAMPLE_USER, InMemoryCalendarStore, make_calendar, make_event};
use mailrs_dav::principal::principal_propfind;

const ITERS: usize = 100;

/// Median per-call time: each sample times `k` back-to-back calls, so a call
/// shorter than the clock's resolution does not read as zero
fn time_median_per_call<F: FnMut()>(k: u32, mut op: F) -> Duration {
    let mut samples = Vec::with_capacity(ITERS);
    for _ in 0..ITERS {
        let start = Instant::now();
        for _ in 0..k {
            op();
        }
        samples.push(start.elapsed() / k);
    }
    samples.sort();
    samples[ITERS / 2]
}

async fn time_median_async<F, Fut>(mut op: F) -> Duration
where
    F: FnMut() -> Fut,
    Fut: std::future::Future<Output = ()>,
{
    let mut samples = Vec::with_capacity(ITERS);
    for _ in 0..ITERS {
        let start = Instant::now();
        op().await;
        samples.push(start.elapsed());
    }
    samples.sort();
    samples[ITERS / 2]
}

#[test]
fn principal_propfind_under_budget() {
    let median = time_median_per_call(10, || {
        let _ = black_box(principal_propfind(black_box(EXAMPLE_USER), black_box("")));
    });

    // mini3, 2026-12-10: max of 5 runs 1216 ns; budget 3x that
    let budget = Duration::from_nanos(3700);
    mailrs_perf_gate::under!("principal_propfind", median, budget);
}

#[tokio::test]
async fn calendar_propfind_depth_1_50_events_under_budget() {
    let mut store =
        InMemoryCalendarStore::new().with_calendar(EXAMPLE_USER, make_calendar(10, "Work"));
    for i in 0..50 {
        store = store.with_event(
            10,
            make_event(
                &format!("evt-{i}"),
                &format!("BEGIN:VEVENT\nUID:evt-{i}\nEND:VEVENT"),
            ),
        );
    }

    let median = time_median_async(|| async {
        let _ = calendar_propfind(&store, EXAMPLE_USER, "Work", 10, 1).await;
    })
    .await;

    // mini3, 2026-12-10: max of 15 runs 23.2 µs; budget 3x that
    let budget = Duration::from_micros(70);
    mailrs_perf_gate::under!("calendar_propfind_depth_1 (50 events)", median, budget);
}

#[tokio::test]
async fn calendar_report_multiget_50_under_budget() {
    let mut store =
        InMemoryCalendarStore::new().with_calendar(EXAMPLE_USER, make_calendar(10, "Work"));
    for i in 0..50 {
        store = store.with_event(
            10,
            make_event(
                &format!("evt-{i}"),
                &format!("BEGIN:VEVENT\nUID:evt-{i}\nSUMMARY:meeting {i}\nEND:VEVENT"),
            ),
        );
    }

    let multiget_body = (0..50)
        .map(|i| format!("<D:href>/dav/calendars/{EXAMPLE_USER}/Work/evt-{i}.ics</D:href>"))
        .collect::<String>();
    let report_body = format!(
        "<C:calendar-multiget xmlns:C=\"urn:ietf:params:xml:ns:caldav\">{multiget_body}</C:calendar-multiget>"
    );

    let median = time_median_async(|| async {
        let _ = calendar_report(&store, EXAMPLE_USER, "Work", 10, &report_body).await;
    })
    .await;

    // multiget builds the full multistatus body, the largest typical payload
    // in CalDAV traffic.
    // mini3, 2026-12-10: max of 15 runs 35.1 µs; budget 3x that
    let budget = Duration::from_micros(110);
    mailrs_perf_gate::under!("calendar_report_multiget (50 events)", median, budget);
}
