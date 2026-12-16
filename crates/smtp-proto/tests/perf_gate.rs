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

use mailrs_smtp_proto::address::{is_valid, split_address};
use mailrs_smtp_proto::parse::parse_command;
use mailrs_smtp_proto::response::format_ehlo_response;

const ITERS: usize = 100;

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
fn parse_command_mail_from_under_budget() {
    let median = time_median_per_call(100, || {
        let _ = black_box(parse_command(black_box(
            "MAIL FROM:<alice@example.com> SIZE=12345\r\n",
        )));
    });
    // mini3, 2026-12-10: max of 15 runs 51 ns; budget is the 200 ns floor
    let budget = Duration::from_nanos(200);
    mailrs_perf_gate::under!("parse_command(MAIL FROM)", median, budget);
}

#[test]
fn parse_command_auth_plain_under_budget() {
    let median = time_median_per_call(100, || {
        let _ = black_box(parse_command(black_box(
            "AUTH PLAIN AGFsaWNlAHBhc3N3b3Jk\r\n",
        )));
    });
    // mini3, 2026-12-10: max of 15 runs 12 ns; budget is the 200 ns floor
    let budget = Duration::from_nanos(200);
    mailrs_perf_gate::under!("parse_command(AUTH PLAIN)", median, budget);
}

#[test]
fn address_is_valid_under_budget() {
    let median = time_median_per_call(300, || {
        black_box(is_valid(black_box("alice.smith+work@example.co.jp")));
    });
    // mini3, 2026-12-10: max of 15 runs 2 ns; budget is the 200 ns floor
    let budget = Duration::from_nanos(200);
    mailrs_perf_gate::under!("is_valid", median, budget);
}

#[test]
fn address_split_under_budget() {
    let median = time_median_per_call(300, || {
        black_box(split_address(black_box("alice.smith+work@example.co.jp")));
    });
    // mini3, 2026-12-10: max of 15 runs 2 ns; budget is the 200 ns floor
    let budget = Duration::from_nanos(200);
    mailrs_perf_gate::under!("split_address", median, budget);
}

#[test]
fn format_ehlo_response_under_budget() {
    let caps = [
        "SIZE 36700160",
        "STARTTLS",
        "8BITMIME",
        "PIPELINING",
        "AUTH PLAIN LOGIN",
        "DSN",
    ];
    let median = time_median_per_call(100, || {
        black_box(format_ehlo_response(
            black_box("mail.example.com"),
            black_box(&caps),
        ));
    });
    // mini3, 2026-12-10: max of 15 runs 44 ns; budget is the 200 ns floor
    let budget = Duration::from_nanos(200);
    mailrs_perf_gate::under!("format_ehlo_response", median, budget);
}
