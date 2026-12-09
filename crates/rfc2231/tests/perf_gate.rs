//! Regression budgets for `mailrs-rfc2231`. See [BUDGETS.md](../BUDGETS.md).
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

use mailrs_rfc2231::{decode_param_value, encode_param};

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
fn encode_ascii_under_budget() {
    let median = time_median_per_call(1000, || {
        black_box(encode_param(
            black_box("filename"),
            black_box("attachment.pdf"),
        ));
    });
    // mini3, 2026-12-10: max of 15 runs 25 ns; budget is the 200 ns floor
    let budget = Duration::from_nanos(200);
    mailrs_perf_gate::under!("encode_ascii", median, budget);
}

#[test]
fn encode_japanese_under_budget() {
    let median = time_median_per_call(100, || {
        black_box(encode_param(
            black_box("filename"),
            black_box("日本語ファイル.pdf"),
        ));
    });
    // mini3, 2026-12-10: max of 15 runs 124 ns; budget 3x that
    let budget = Duration::from_nanos(380);
    mailrs_perf_gate::under!("encode_japanese", median, budget);
}

#[test]
fn decode_quoted_under_budget() {
    let median = time_median_per_call(1000, || {
        black_box(decode_param_value(black_box("\"attachment.pdf\"")));
    });
    // mini3, 2026-12-10: max of 15 runs 5 ns; budget is the 200 ns floor
    let budget = Duration::from_nanos(200);
    mailrs_perf_gate::under!("decode_quoted", median, budget);
}

#[test]
fn decode_extended_utf8_under_budget() {
    let median = time_median_per_call(300, || {
        black_box(decode_param_value(black_box(
            "UTF-8''%E6%97%A5%E6%9C%AC.pdf",
        )));
    });
    // mini3, 2026-12-10: max of 15 runs 42 ns; budget is the 200 ns floor
    let budget = Duration::from_nanos(200);
    mailrs_perf_gate::under!("decode_extended", median, budget);
}
