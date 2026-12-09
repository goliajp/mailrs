//! Regression budgets for `mailrs-mime`. See [BUDGETS.md](../BUDGETS.md).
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

use mailrs_mime::parse;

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

const SIMPLE: &[u8] = b"Content-Type: text/plain\r\n\r\nhello";

const MULTIPART: &[u8] = b"Content-Type: multipart/alternative; boundary=\"x\"\r\n\
\r\n\
--x\r\n\
Content-Type: text/plain\r\n\
\r\n\
hello\r\n\
--x\r\n\
Content-Type: text/html\r\n\
\r\n\
<p>hello</p>\r\n\
--x--\r\n";

const INVITE: &[u8] = b"Content-Type: multipart/alternative; boundary=\"x\"\r\n\
\r\n\
--x\r\n\
Content-Type: text/plain\r\n\
\r\n\
Meeting invitation\r\n\
--x\r\n\
Content-Type: text/calendar; method=REQUEST; charset=utf-8\r\n\
\r\n\
BEGIN:VCALENDAR\r\nVERSION:2.0\r\nEND:VCALENDAR\r\n\
--x--\r\n";

#[test]
fn parse_simple_under_budget() {
    let median = time_median_per_call(1000, || {
        let _ = black_box(parse(black_box(SIMPLE)));
    });
    // mini3, 2026-12-10: max of 5 runs 30 ns; budget is the 200 ns floor
    let budget = Duration::from_nanos(200);
    mailrs_perf_gate::under!("parse_simple", median, budget);
}

#[test]
fn parse_multipart_under_budget() {
    let median = time_median_per_call(30, || {
        let _ = black_box(parse(black_box(MULTIPART)));
    });
    // mini3, 2026-12-10: max of 5 runs 480 ns; budget 3x that
    let budget = Duration::from_nanos(1500);
    mailrs_perf_gate::under!("parse_multipart", median, budget);
}

#[test]
fn find_text_calendar_under_budget() {
    let median = time_median_per_call(30, || {
        let p = black_box(parse(black_box(INVITE)));
        let _ = black_box(p.find_by_content_type(black_box("text/calendar")));
    });
    // mini3, 2026-12-10: max of 5 runs 520 ns; budget 3x that
    let budget = Duration::from_nanos(1600);
    mailrs_perf_gate::under!("find_text_calendar", median, budget);
}
