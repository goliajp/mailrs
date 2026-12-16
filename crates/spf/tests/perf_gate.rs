//! Regression budgets for `mailrs-spf`. See [BUDGETS.md](../BUDGETS.md).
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

use mailrs_spf::Record;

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
fn parse_simple_under_budget() {
    let median = time_median_per_call(300, || {
        let _ = black_box(Record::parse(black_box("v=spf1 ip4:203.0.113.0/24 -all")));
    });
    // mini3, 2026-12-10: max of 5 runs 31 ns; budget is the 200 ns floor
    let budget = Duration::from_nanos(200);
    mailrs_perf_gate::under!("parse_simple", median, budget);
}

#[test]
fn parse_complex_under_budget() {
    let input = "v=spf1 ip4:203.0.113.0/24 ip4:198.51.100.0/24 ip6:2001:db8::/32 \
                 a:mail.example.com mx:example.com include:_spf.google.com \
                 include:spf.protection.outlook.com -all";
    let median = time_median_per_call(100, || {
        let _ = black_box(Record::parse(black_box(input)));
    });
    // mini3, 2026-12-10: max of 5 runs 167 ns; budget 3x that
    let budget = Duration::from_nanos(510);
    mailrs_perf_gate::under!("parse_complex", median, budget);
}
