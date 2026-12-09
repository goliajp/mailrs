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
use std::net::Ipv4Addr;
use std::time::{Duration, Instant};

use mailrs_dnsbl::{dnsbl_query, interpret_spamhaus, reverse_ipv4};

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
fn reverse_ipv4_under_budget() {
    let ip = Ipv4Addr::new(203, 0, 113, 42);
    let median = time_median_per_call(1000, || {
        black_box(reverse_ipv4(black_box(ip)));
    });
    // mini3, 2026-12-10: max of 15 runs 26 ns; budget is the 200 ns floor
    let budget = Duration::from_nanos(200);
    mailrs_perf_gate::under!("reverse_ipv4", median, budget);
}

#[test]
fn dnsbl_query_under_budget() {
    let r = reverse_ipv4(Ipv4Addr::new(203, 0, 113, 42));
    let median = time_median_per_call(1000, || {
        black_box(dnsbl_query(black_box(&r), black_box("zen.spamhaus.org")));
    });
    // mini3, 2026-12-10: max of 15 runs 8 ns; budget is the 200 ns floor
    let budget = Duration::from_nanos(200);
    mailrs_perf_gate::under!("dnsbl_query", median, budget);
}

#[test]
fn interpret_spamhaus_under_budget() {
    let ip = Ipv4Addr::new(127, 0, 0, 2);
    let median = time_median_per_call(1000, || {
        black_box(interpret_spamhaus(black_box(ip)));
    });
    // mini3, 2026-12-10: max of 15 runs 0 ns; budget is the 200 ns floor
    let budget = Duration::from_nanos(200);
    mailrs_perf_gate::under!("interpret_spamhaus", median, budget);
}
