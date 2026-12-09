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
use std::net::Ipv4Addr;
use std::time::{Duration, Instant};

use mailrs_shield::dnsbl::{interpret_spamhaus, reverse_ipv4};
use mailrs_shield::greylist::{GreylistConfig, evaluate_triplet, triplet_key};
use mailrs_shield::ptr::ptr_score_from_names;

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
fn dnsbl_reverse_ipv4_under_budget() {
    let median = time_median_per_call(300, || {
        black_box(reverse_ipv4(black_box(Ipv4Addr::new(1, 2, 3, 4))));
    });
    // mini3, 2026-12-10: max of 15 runs 79 ns; budget 3x that
    let budget = Duration::from_nanos(240);
    mailrs_perf_gate::under!("reverse_ipv4", median, budget);
}

#[test]
fn dnsbl_interpret_spamhaus_under_budget() {
    let median = time_median_per_call(1000, || {
        black_box(interpret_spamhaus(black_box(Ipv4Addr::new(127, 0, 0, 2))));
    });
    // mini3, 2026-12-10: max of 15 runs 0 ns; budget is the 200 ns floor
    let budget = Duration::from_nanos(200);
    mailrs_perf_gate::under!("interpret_spamhaus", median, budget);
}

#[test]
fn greylist_evaluate_retry_under_budget() {
    let cfg = GreylistConfig::default();
    let median = time_median_per_call(1000, || {
        black_box(evaluate_triplet(
            black_box(Some(1000)),
            black_box(2000),
            black_box(&cfg),
        ));
    });
    // mini3, 2026-12-10: max of 15 runs 0 ns; budget is the 200 ns floor
    let budget = Duration::from_nanos(200);
    mailrs_perf_gate::under!("evaluate_triplet", median, budget);
}

#[test]
fn greylist_triplet_key_under_budget() {
    let median = time_median_per_call(100, || {
        black_box(triplet_key(
            black_box("192.0.2.1"),
            black_box("alice@example.com"),
            black_box("bob@example.org"),
        ));
    });
    // mini3, 2026-12-10: max of 15 runs 33 ns; budget is the 200 ns floor
    let budget = Duration::from_nanos(200);
    mailrs_perf_gate::under!("triplet_key", median, budget);
}

#[test]
fn ptr_score_match_under_budget() {
    let names = vec![
        "mail.example.com.".into(),
        "mx1.example.com.".into(),
        "mx2.example.com.".into(),
    ];
    let median = time_median_per_call(100, || {
        black_box(ptr_score_from_names(
            black_box(&names),
            black_box("example.com"),
        ));
    });
    // mini3, 2026-12-10: max of 15 runs 56 ns; budget is the 200 ns floor
    let budget = Duration::from_nanos(200);
    mailrs_perf_gate::under!("ptr_score_from_names", median, budget);
}
