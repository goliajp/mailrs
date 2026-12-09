//! Performance regression gates. See [BUDGETS.md](../BUDGETS.md).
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

use mailrs_maildir::{Flag, add_flag, parse_flags, serialize_flags};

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

#[test]
fn parse_flags_all_standard_under_budget() {
    let median = time_median_per_call(1000, || {
        black_box(parse_flags(black_box("FRPST")));
    });
    // mini3, 2026-12-10: max of 15 runs 1 ns; budget is the 200 ns floor
    let budget = Duration::from_nanos(200);
    mailrs_perf_gate::under!("parse_flags(FRPST)", median, budget);
}

#[test]
fn serialize_flags_all_standard_under_budget() {
    let all = vec![
        Flag::Flagged,
        Flag::Replied,
        Flag::Passed,
        Flag::Seen,
        Flag::Trashed,
    ];
    let median = time_median_per_call(1000, || {
        black_box(serialize_flags(black_box(&all)));
    });
    // mini3, 2026-12-10: max of 15 runs 41 ns; budget is the 200 ns floor
    let budget = Duration::from_nanos(200);
    mailrs_perf_gate::under!("serialize_flags(5 flags)", median, budget);
}

#[test]
fn add_flag_to_existing_under_budget() {
    let median = time_median_per_call(1000, || {
        black_box(add_flag(black_box("FR"), black_box(Flag::Seen)));
    });
    // mini3, 2026-12-10: max of 15 runs 33 ns; budget is the 200 ns floor
    let budget = Duration::from_nanos(200);
    mailrs_perf_gate::under!("add_flag", median, budget);
}
