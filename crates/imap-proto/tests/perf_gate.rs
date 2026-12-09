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

use mailrs_imap_proto::command::parse_command;
use mailrs_imap_proto::response::format_fetch;
use mailrs_imap_proto::sequence::{parse_sequence_set, sequence_set_to_uids};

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

#[test]
fn parse_command_complex_uid_search_under_budget() {
    let cmd =
        "a004 UID SEARCH SINCE 1-Jan-2026 NOT DELETED OR FROM alice@example.com SUBJECT urgent\r\n";
    let median = time_median_per_call(100, || {
        let _ = black_box(parse_command(black_box(cmd)));
    });
    // mini3, 2026-12-10: max of 5 runs 208 ns; budget 3x that
    let budget = Duration::from_nanos(630);
    mailrs_perf_gate::under!("parse_command(complex UID SEARCH)", median, budget);
}

#[test]
fn sequence_set_expand_to_uids_under_budget() {
    let set = parse_sequence_set("1:1000,2000:3000,5000").unwrap();
    let median = time_median(|| {
        let _ = sequence_set_to_uids(&set, 10_000);
    });
    // mini3, 2026-12-10: max of 5 runs 2916 ns; budget 3x that
    let budget = Duration::from_nanos(8800);
    mailrs_perf_gate::under!("sequence_set_to_uids", median, budget);
}

#[test]
fn format_fetch_4_items_under_budget() {
    let items = vec![
        ("FLAGS".to_string(), "(\\Seen \\Recent)".to_string()),
        (
            "INTERNALDATE".to_string(),
            "\"20-May-2026 12:00:00 +0900\"".to_string(),
        ),
        ("RFC822.SIZE".to_string(), "4096".to_string()),
        ("UID".to_string(), "42".to_string()),
    ];
    let median = time_median_per_call(100, || {
        let _ = black_box(format_fetch(black_box(1), black_box(&items)));
    });
    // mini3, 2026-12-10: max of 5 runs 375 ns; budget 3x that
    let budget = Duration::from_nanos(1200);
    mailrs_perf_gate::under!("format_fetch", median, budget);
}
