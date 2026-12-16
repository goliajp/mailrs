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

use mailrs_webhook_signature::{format_header, parse_header, sign, verify};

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
fn sign_short_under_budget() {
    let secret = b"32-byte-shared-webhook-secret-aa";
    let payload = b"{\"event\":\"new_message\"}";
    let median = time_median_per_call(100, || {
        black_box(sign(black_box(secret), black_box(payload)));
    });
    // mini3, 2026-12-10: max of 15 runs 166 ns; budget 3x that
    let budget = Duration::from_nanos(500);
    mailrs_perf_gate::under!("sign_short", median, budget);
}

#[test]
fn verify_correct_under_budget() {
    let secret = b"32-byte-shared-webhook-secret-aa";
    let payload = b"{\"event\":\"new_message\"}";
    let sig = sign(secret, payload);
    let median = time_median_per_call(100, || {
        black_box(verify(
            black_box(secret),
            black_box(payload),
            black_box(&sig),
        ));
    });
    // mini3, 2026-12-10: max of 15 runs 183 ns; budget 3x that
    let budget = Duration::from_nanos(550);
    mailrs_perf_gate::under!("verify_correct", median, budget);
}

#[test]
fn format_header_under_budget() {
    let sig = "a".repeat(64);
    let median = time_median_per_call(1000, || {
        black_box(format_header(black_box(&sig)));
    });
    // mini3, 2026-12-10: max of 15 runs 8 ns; budget is the 200 ns floor
    let budget = Duration::from_nanos(200);
    mailrs_perf_gate::under!("format_header", median, budget);
}

#[test]
fn parse_header_under_budget() {
    let value = "sha256=abcdef0123456789";
    let median = time_median_per_call(1000, || {
        black_box(parse_header(black_box(value)));
    });
    // mini3, 2026-12-10: max of 15 runs 2 ns; budget is the 200 ns floor
    let budget = Duration::from_nanos(200);
    mailrs_perf_gate::under!("parse_header", median, budget);
}
