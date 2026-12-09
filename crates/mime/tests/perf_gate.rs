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

use std::time::{Duration, Instant};

use mailrs_mime::parse;

const ITERS: usize = 200;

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
    let median = time_median(|| {
        let _ = parse(SIMPLE);
    });
    // mini3, 2026-12-10: max of 5 runs 42 ns; budget 3x that
    let budget = Duration::from_nanos(130);
    mailrs_perf_gate::under!("parse_simple", median, budget);
}

#[test]
fn parse_multipart_under_budget() {
    let median = time_median(|| {
        let _ = parse(MULTIPART);
    });
    // mini3, 2026-12-10: max of 5 runs 709 ns; budget 3x that
    let budget = Duration::from_nanos(2200);
    mailrs_perf_gate::under!("parse_multipart", median, budget);
}

#[test]
fn find_text_calendar_under_budget() {
    let median = time_median(|| {
        let p = parse(INVITE);
        let _ = p.find_by_content_type("text/calendar");
    });
    // mini3, 2026-12-10: max of 5 runs 875 ns; budget 3x that
    let budget = Duration::from_nanos(2700);
    mailrs_perf_gate::under!("find_text_calendar", median, budget);
}
