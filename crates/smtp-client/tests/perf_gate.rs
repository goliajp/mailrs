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
use std::time::{Duration, Instant};

use mailrs_smtp_client::connection::dot_stuff;
use mailrs_smtp_client::mx::{MxRecord, sort_mx_records};
use mailrs_smtp_client::response::parse_response;

const ITERS: usize = 100;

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

const LONG_EHLO: &str = "\
250-smtp.example.com Hello [192.0.2.1]\r\n\
250-SIZE 36700160\r\n\
250-STARTTLS\r\n\
250-8BITMIME\r\n\
250-PIPELINING\r\n\
250-AUTH PLAIN LOGIN\r\n\
250-CHUNKING\r\n\
250-DSN\r\n\
250-SMTPUTF8\r\n\
250 ENHANCEDSTATUSCODES\r\n";

#[test]
fn parse_response_long_ehlo_under_budget() {
    let median = time_median(|| {
        let _ = parse_response(LONG_EHLO);
    });
    // mini3, 2026-12-10: max of 5 runs 167 ns; budget 3x that
    let budget = Duration::from_nanos(510);
    mailrs_perf_gate::under!("parse_response(LONG_EHLO)", median, budget);
}

#[test]
fn dot_stuff_body_with_dots_under_budget() {
    let body_with_dots = format!(
        "From: a@x\r\nTo: b@x\r\nSubject: dots\r\n\r\n{}",
        ".dot at start of every other line\r\nnormal line\r\n".repeat(50)
    );
    let median = time_median(|| {
        let _ = dot_stuff(body_with_dots.as_bytes());
    });
    // mini3, 2026-12-10: max of 5 runs 1292 ns; budget 3x that
    let budget = Duration::from_nanos(3900);
    mailrs_perf_gate::under!("dot_stuff(with dots)", median, budget);
}

#[test]
fn sort_mx_records_n20_under_budget() {
    let mut records: Vec<MxRecord> = (0..20)
        .map(|i| MxRecord {
            exchange: format!("mx{i}.example.com"),
            priority: (i * 7 + 13) % 100,
        })
        .collect();
    let median = time_median_per_call(100, || {
        sort_mx_records(black_box(&mut records));
    });
    // mini3, 2026-12-10: max of 5 runs 10 ns; budget is the 50 ns floor
    let budget = Duration::from_nanos(50);
    mailrs_perf_gate::under!("sort_mx_records(n=20)", median, budget);
}
