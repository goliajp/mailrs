//! Regression budgets. See [BUDGETS.md](../BUDGETS.md).
//!
//! Release only: `scripts/perf-gates.sh` runs these in the profile the budgets
//! were measured in. A debug build on another machine measures that machine.
#![cfg(not(debug_assertions))]

use std::hint::black_box;
use std::net::IpAddr;
use std::time::{Duration, Instant};

use mailrs_auth_guard::{AuthCheck, AuthGuard, AuthGuardConfig};

const ITERS: usize = 200;

/// Fixed unix-seconds "now" for the guard calls under test.
const NOW: u64 = 1_700_000_000;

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
fn check_empty_map_under_budget() {
    let guard = AuthGuard::new(AuthGuardConfig::default());
    let ip: IpAddr = "192.0.2.1".parse().unwrap();
    let median = time_median_per_call(100, || {
        let r = black_box(guard.check(black_box(ip), black_box("alice"), black_box(NOW)));
        assert!(matches!(r, AuthCheck::Allowed));
    });
    // mini3, 2026-12-10: max of 5 runs 31 ns; budget is the 200 ns floor
    let budget = Duration::from_nanos(200);
    mailrs_perf_gate::under!("check_empty", median, budget);
}

#[test]
fn check_locked_out_under_budget() {
    let guard = AuthGuard::new(AuthGuardConfig::default());
    let ip: IpAddr = "192.0.2.2".parse().unwrap();
    for _ in 0..10 {
        guard.record_failure(ip, "bob", NOW);
    }
    let median = time_median_per_call(100, || {
        let r = black_box(guard.check(black_box(ip), black_box("bob"), black_box(NOW)));
        assert!(matches!(r, AuthCheck::LockedOut { .. }));
    });
    // mini3, 2026-12-10: max of 5 runs 37 ns; budget is the 200 ns floor
    let budget = Duration::from_nanos(200);
    mailrs_perf_gate::under!("check_locked_out", median, budget);
}

#[test]
fn record_failure_repeat_under_budget() {
    let guard = AuthGuard::new(AuthGuardConfig::default());
    let ip: IpAddr = "192.0.2.3".parse().unwrap();
    // prime
    guard.record_failure(ip, "carol", NOW);
    let median = time_median_per_call(300, || {
        guard.record_failure(black_box(ip), black_box("carol"), black_box(NOW));
    });
    // mini3, 2026-12-10: max of 5 runs 28 ns; budget is the 200 ns floor
    let budget = Duration::from_nanos(200);
    mailrs_perf_gate::under!("record_failure_repeat", median, budget);
}

#[test]
fn cleanup_stale_under_budget_1k_entries() {
    let guard = AuthGuard::new(AuthGuardConfig::default());
    // pre-populate 1000 entries
    for octet in 0..=255u8 {
        for low in 0..4u8 {
            let ip: IpAddr = format!("10.{octet}.0.{low}").parse().unwrap();
            guard.record_failure(ip, "x", NOW);
        }
    }
    let median = time_median_per_call(10, || {
        // cleanup with current time (preserves all active records)
        guard.cleanup_stale(black_box(NOW));
    });
    // mini3, 2026-12-10: max of 5 runs 1712 ns; budget 3x that
    let budget = Duration::from_nanos(5200);
    mailrs_perf_gate::under!("cleanup_stale_1k", median, budget);
}
