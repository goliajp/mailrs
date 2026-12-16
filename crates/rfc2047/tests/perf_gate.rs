//! Regression-catch budgets. See [`BUDGETS.md`](../BUDGETS.md).
//!
//! Release only: `scripts/perf-gates.sh` runs these in the profile the budgets
//! were measured in. A debug build on another machine measures that machine.
#![cfg(not(debug_assertions))]

use std::hint::black_box;
use std::time::{Duration, Instant};

use mailrs_rfc2047::decode;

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
fn ascii_passthrough_under_budget() {
    let input = b"This is an ASCII subject, plain English with no encoding.";
    let median = time_median_per_call(1000, || {
        black_box(decode(black_box(input)));
    });
    // mini3, 2026-12-10: max of 15 runs 18 ns; budget is the 200 ns floor
    let budget = Duration::from_nanos(200);
    mailrs_perf_gate::under!("ascii_passthrough", median, budget);
}

#[test]
fn utf8_base64_under_budget() {
    let input = b"=?UTF-8?B?VGVzdCBNZXNzYWdl?=";
    let median = time_median_per_call(300, || {
        black_box(decode(black_box(input)));
    });
    // mini3, 2026-12-10: max of 15 runs 60 ns; budget is the 200 ns floor
    let budget = Duration::from_nanos(200);
    mailrs_perf_gate::under!("utf8_base64", median, budget);
}

#[test]
fn iso_2022_jp_under_budget() {
    let input = b"=?ISO-2022-JP?B?GyRCJDMkcyRLJEEkTxsoQg==?=";
    let median = time_median_per_call(100, || {
        black_box(decode(black_box(input)));
    });
    // mini3, 2026-12-10: max of 15 runs 230 ns; budget 3x that
    let budget = Duration::from_nanos(690);
    mailrs_perf_gate::under!("iso_2022_jp", median, budget);
}

#[test]
fn mixed_ascii_and_encoded_under_budget() {
    let input = b"Re: =?UTF-8?B?VGVzdA==?= regarding the proposal";
    let median = time_median_per_call(300, || {
        black_box(decode(black_box(input)));
    });
    // mini3, 2026-12-10: max of 15 runs 72 ns; budget 3x that
    let budget = Duration::from_nanos(220);
    mailrs_perf_gate::under!("mixed_ascii_and_encoded", median, budget);
}
