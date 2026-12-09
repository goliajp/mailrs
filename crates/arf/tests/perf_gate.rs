//! Regression budgets for `mailrs-arf`. See [BUDGETS.md](../BUDGETS.md).
//!
//! Release only: `scripts/perf-gates.sh` runs these in the profile the budgets
//! were measured in. A debug build on another machine measures that machine.
#![cfg(not(debug_assertions))]

use std::hint::black_box;
use std::time::{Duration, Instant};

use mailrs_arf::parse;

const ITERS: usize = 200;

const HOTMAIL_FBL_SAMPLE: &[u8] = b"From: staff@hotmail.com\r\n\
Subject: complaint\r\n\
Content-Type: multipart/report; report-type=feedback-report\r\n\
\r\n\
--b\r\n\
Content-Type: message/feedback-report\r\n\
\r\n\
Feedback-Type: abuse\r\n\
User-Agent: Hotmail FBL\r\n\
Version: 1\r\n\
Original-Mail-From: <bulk@example.com>\r\n\
Original-Rcpt-To: <victim@hotmail.com>\r\n\
Source-IP: 192.0.2.42\r\n\
Reported-Domain: example.com\r\n";

const NOT_ARF: &[u8] = b"From: a@b.com\r\nSubject: hi\r\n\r\nbody";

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
fn parse_hotmail_under_budget() {
    let median = time_median(|| {
        let _ = parse(HOTMAIL_FBL_SAMPLE);
    });
    // mini3, 2026-12-10: max of 5 runs 792 ns; budget 3x that
    mailrs_perf_gate::under!("parse Hotmail sample", median, Duration::from_nanos(2400));
}

#[test]
fn parse_early_exit_under_budget() {
    let median = time_median_per_call(300, || {
        black_box(parse(black_box(NOT_ARF)));
    });
    // mini3, 2026-12-10: max of 5 runs 7 ns; budget is the 50 ns floor
    mailrs_perf_gate::under!("parse non-ARF early-exit", median, Duration::from_nanos(50));
}
