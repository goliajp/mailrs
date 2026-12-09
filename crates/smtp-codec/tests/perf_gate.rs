//! Regression budgets for `mailrs-smtp-codec`. See BUDGETS.md.
//!
//! Release only: `scripts/perf-gates.sh` runs these in the profile the budgets
//! were measured in. A debug build on another machine measures that machine.
#![cfg(not(debug_assertions))]

use mailrs_smtp_codec::{has_smuggle_sequence, normalize_line_endings};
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
fn has_smuggle_sequence_under_budget() {
    let payload = b"hello world\r\nthis is a typical DATA payload\r\n.\r\n";
    let median = time_median_per_call(1000, || {
        black_box(has_smuggle_sequence(black_box(payload)));
    });
    // Budget: 10 µs (release < 100 ns for short payloads).
    mailrs_perf_gate::under!("has_smuggle_sequence", median, Duration::from_micros(10));
}

#[test]
fn normalize_line_endings_under_budget() {
    // 1 KB body with bare-LF line endings every 80 bytes — represents
    // the worst case (every line ending rewrites). Per v4 round 1
    // measurements, release ≈ 152 ns. Budget at 100 µs gives ~660×
    // headroom: catches order-of-magnitude regressions (e.g.
    // accidental removal of the memchr2-anchored chunked copy).
    let mut payload = Vec::with_capacity(1024);
    while payload.len() < 1024 {
        payload.extend_from_slice(&[b'x'; 79]);
        payload.push(b'\n');
    }
    payload.truncate(1024);
    let median = time_median_per_call(100, || {
        black_box(normalize_line_endings(black_box(&payload)));
    });
    mailrs_perf_gate::under!("normalize_line_endings", median, Duration::from_micros(100));
}
