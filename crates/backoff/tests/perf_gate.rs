//! Regression budgets. See [BUDGETS.md](../BUDGETS.md).
//!
//! Release-profile only. The budgets here were derived from an optimised
//! build. A dev build runs the same code roughly an order of magnitude
//! slower, so in debug they assert how contended the host is rather than
//! how fast the code is — `cargo test --workspace` runs hundreds of test
//! binaries at once, and under that burst dkim and mime each went red
//! while passing ten out of ten in isolation.
//!
//! Nothing here is weakened: the numbers are untouched and still enforced
//! where they were measured. Run them with `./scripts/perf-gates.sh`.
#![cfg(not(debug_assertions))]

use std::hint::black_box;
use std::time::{Duration, Instant};

use mailrs_backoff::{Backoff, Jitter};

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
fn base_delay_under_budget() {
    let b = Backoff::smtp_outbound();
    let median = time_median_per_call(1000, || {
        black_box(b.base_delay(black_box(3)));
    });
    // mini3, 2026-12-10: max of 15 runs 1 ns; budget is the 200 ns floor
    let budget = Duration::from_nanos(200);
    mailrs_perf_gate::under!("base_delay", median, budget);
}

#[test]
fn delay_none_under_budget() {
    let b = Backoff {
        initial: Duration::from_secs(60),
        multiplier: 2.0,
        max: Duration::from_secs(3600),
        jitter: Jitter::None,
    };
    let median = time_median_per_call(1000, || {
        black_box(b.delay(black_box(3), black_box(42)));
    });
    // mini3, 2026-12-10: max of 15 runs 1 ns; budget is the 200 ns floor
    let budget = Duration::from_nanos(200);
    mailrs_perf_gate::under!("delay/none", median, budget);
}

#[test]
fn delay_full_jitter_under_budget() {
    let b = Backoff::smtp_outbound();
    let median = time_median_per_call(1000, || {
        black_box(b.delay(black_box(3), black_box(42)));
    });
    // mini3, 2026-12-10: max of 15 runs 1 ns; budget is the 200 ns floor
    let budget = Duration::from_nanos(200);
    mailrs_perf_gate::under!("delay/full", median, budget);
}

#[test]
fn delay_high_attempt_capped_under_budget() {
    let b = Backoff::smtp_outbound();
    // attempt=100 — multiplier^100 is huge but cap saves us
    let median = time_median_per_call(1000, || {
        black_box(b.delay(black_box(100), black_box(42)));
    });
    // mini3, 2026-12-10: max of 15 runs 1 ns; budget is the 200 ns floor
    let budget = Duration::from_nanos(200);
    mailrs_perf_gate::under!("delay/high_attempt", median, budget);
}
