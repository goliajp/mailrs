//! Regression budgets for `mailrs-srs`. See [BUDGETS.md](../BUDGETS.md).
//!
//! Release only: `scripts/perf-gates.sh` runs these in the profile the budgets
//! were measured in. A debug build on another machine measures that machine.
#![cfg(not(debug_assertions))]

use std::hint::black_box;
use std::time::{Duration, Instant};

use mailrs_srs::{DEFAULT_TIMESTAMP_WINDOW_DAYS, reverse, rewrite};

const ITERS: usize = 200;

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

#[test]
fn rewrite_under_budget() {
    let median = time_median_per_call(100, || {
        black_box(rewrite(
            black_box("alice@example.com"),
            black_box("mx.golia.jp"),
            black_box("shared-secret-key"),
        ));
    });
    // mini3, 2026-12-10: max of 15 runs 207 ns; budget 3x that
    let budget = Duration::from_nanos(630);
    mailrs_perf_gate::under!("rewrite", median, budget);
}

#[test]
fn reverse_success_under_budget() {
    let secret = "shared-secret-key";
    let rewritten = rewrite("alice@example.com", "mx.golia.jp", secret);
    let median = time_median_per_call(100, || {
        let r = black_box(reverse(
            black_box(&rewritten),
            black_box(secret),
            black_box(DEFAULT_TIMESTAMP_WINDOW_DAYS),
        ));
        assert!(r.is_some());
    });
    // mini3, 2026-12-10: max of 15 runs 200 ns; budget 3x that
    let budget = Duration::from_nanos(600);
    mailrs_perf_gate::under!("reverse_success", median, budget);
}

#[test]
fn reverse_wrong_secret_constant_time_under_budget() {
    let rewritten = rewrite("alice@example.com", "mx.golia.jp", "right-secret");
    let median = time_median_per_call(100, || {
        let r = black_box(reverse(
            black_box(&rewritten),
            black_box("wrong-secret"),
            black_box(DEFAULT_TIMESTAMP_WINDOW_DAYS),
        ));
        assert!(r.is_none());
    });
    // mini3, 2026-12-10: max of 15 runs 140 ns; budget 3x that
    let budget = Duration::from_nanos(420);
    mailrs_perf_gate::under!("reverse_wrong_secret", median, budget);
}

#[test]
fn reverse_malformed_under_budget() {
    let median = time_median_per_call(1000, || {
        let r = black_box(reverse(
            black_box("not-an-srs-address@example"),
            black_box("secret"),
            black_box(DEFAULT_TIMESTAMP_WINDOW_DAYS),
        ));
        assert!(r.is_none());
    });
    // mini3, 2026-12-10: max of 15 runs 10 ns; budget is the 200 ns floor
    let budget = Duration::from_nanos(200);
    mailrs_perf_gate::under!("reverse_malformed", median, budget);
}
