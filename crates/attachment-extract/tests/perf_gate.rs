//! Regression budgets for `mailrs-attachment-extract`. See BUDGETS.md.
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

use mailrs_attachment_extract::extraction_method;
use std::hint::black_box;
use std::time::{Duration, Instant};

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
fn extraction_method_dispatch_under_budget() {
    let median = time_median_per_call(1000, || {
        let _ = black_box(extraction_method(black_box("text/plain")));
    });
    // mini3, 2026-12-10: max of 5 runs 7 ns; budget is the 200 ns floor
    mailrs_perf_gate::under!("extraction_method", median, Duration::from_nanos(200));
}
