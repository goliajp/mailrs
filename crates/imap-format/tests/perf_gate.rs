//! Regression budgets for `mailrs-imap-format`. See BUDGETS.md.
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

use mailrs_imap_format::{format_imap_flags, parse_imap_flags};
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
fn format_flags_under_budget() {
    let median = time_median_per_call(1000, || {
        black_box(format_imap_flags(black_box(0b1111)));
    });
    // mini3, 2026-12-10: max of 15 runs 8 ns; budget is the 200 ns floor
    mailrs_perf_gate::under!("format_imap_flags", median, Duration::from_nanos(200));
}

#[test]
fn parse_flags_under_budget() {
    let median = time_median_per_call(1000, || {
        black_box(parse_imap_flags(black_box("\\Seen \\Answered \\Flagged")));
    });
    // mini3, 2026-12-10: max of 15 runs 23 ns; budget is the 200 ns floor
    mailrs_perf_gate::under!("parse_imap_flags", median, Duration::from_nanos(200));
}
