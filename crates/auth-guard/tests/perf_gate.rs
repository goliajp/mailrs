//! Regression budgets. See [BUDGETS.md](../BUDGETS.md).
//!
//! Release only: `scripts/perf-gates.sh` runs these in the profile the budgets
//! were measured in. A debug build on another machine measures that machine.
#![cfg(not(debug_assertions))]

use std::net::IpAddr;
use std::time::{Duration, Instant};

use mailrs_auth_guard::{AuthCheck, AuthGuard, AuthGuardConfig};

const ITERS: usize = 200;

/// Fixed unix-seconds "now" for the guard calls under test.
const NOW: u64 = 1_700_000_000;

fn time_median<F: FnMut()>(mut op: F) -> Duration {
    let mut samples = Vec::with_capacity(ITERS);
    for _ in 0..ITERS {
        let start = Instant::now();
        op();
        samples.push(start.elapsed());
    }
    samples.sort();
    samples[ITERS / 2]
}

#[test]
fn check_empty_map_under_budget() {
    let guard = AuthGuard::new(AuthGuardConfig::default());
    let ip: IpAddr = "192.0.2.1".parse().unwrap();
    let median = time_median(|| {
        let r = guard.check(ip, "alice", NOW);
        assert!(matches!(r, AuthCheck::Allowed));
    });
    // mini3, 2026-12-10: max of 5 runs 375 ns; budget 3x that
    let budget = Duration::from_nanos(1200);
    mailrs_perf_gate::under!("check_empty", median, budget);
}

#[test]
fn check_locked_out_under_budget() {
    let guard = AuthGuard::new(AuthGuardConfig::default());
    let ip: IpAddr = "192.0.2.2".parse().unwrap();
    for _ in 0..10 {
        guard.record_failure(ip, "bob", NOW);
    }
    let median = time_median(|| {
        let r = guard.check(ip, "bob", NOW);
        assert!(matches!(r, AuthCheck::LockedOut { .. }));
    });
    // mini3, 2026-12-10: max of 5 runs 375 ns; budget 3x that
    let budget = Duration::from_nanos(1200);
    mailrs_perf_gate::under!("check_locked_out", median, budget);
}

#[test]
fn record_failure_repeat_under_budget() {
    let guard = AuthGuard::new(AuthGuardConfig::default());
    let ip: IpAddr = "192.0.2.3".parse().unwrap();
    // prime
    guard.record_failure(ip, "carol", NOW);
    let median = time_median(|| {
        guard.record_failure(ip, "carol", NOW);
    });
    // mini3, 2026-12-10: max of 5 runs 125 ns; budget 3x that
    let budget = Duration::from_nanos(380);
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
    let median = time_median(|| {
        // cleanup with current time (preserves all active records)
        guard.cleanup_stale(NOW);
    });
    // mini3, 2026-12-10: max of 5 runs 1667 ns; budget 3x that
    let budget = Duration::from_nanos(5100);
    mailrs_perf_gate::under!("cleanup_stale_1k", median, budget);
}
