//! Regression budgets for `mailrs-dkim`. See [BUDGETS.md](../BUDGETS.md).
//!
//! Release-profile only. Every budget in this file was measured against
//! an optimised build (`canon_body/relaxed` is ~140 ns there against a
//! 5 µs budget); a dev build runs the same code roughly 35× slower, so
//! the margin that looks like 35× is actually about zero. It held only
//! while the machine was idle — under the parallel load `cargo test
//! --workspace` creates for itself the median crossed 5 µs and the gate
//! went red, ten out of ten times green when run alone.
//!
//! A gate that reports how busy the host is, rather than how fast the
//! code is, teaches everyone to skip past red. Rather than inflate the
//! numbers — which would drop real coverage in release too — the file
//! compiles only when the budgets are meaningful. Run it with
//! `cargo test -p mailrs-dkim --release`.
#![cfg(not(debug_assertions))]

use std::hint::black_box;
use std::time::{Duration, Instant};

use mailrs_dkim::canon::{canonicalize_body, canonicalize_header};
use mailrs_dkim::header::{Canon, DkimHeader};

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
fn parse_minimal_under_budget() {
    let header = "v=1; a=rsa-sha256; d=e.com; s=s; h=From; bh=AAAA; b=BBBB";
    let median = time_median_per_call(30, || {
        let _ = black_box(DkimHeader::parse(black_box(header)));
    });
    // mini3, 2026-12-10: max of 5 runs 500 ns; budget 3x that
    let budget = Duration::from_nanos(1500);
    mailrs_perf_gate::under!("parse_minimal", median, budget);
}

#[test]
fn parse_realistic_under_budget() {
    let header = " v=1; a=rsa-sha256; c=relaxed/relaxed; d=example.com; s=mail;\r\n\
                   \th=From:To:Subject:Date:Message-ID:MIME-Version:Content-Type;\r\n\
                   \tbh=AAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAA=;\r\n\
                   \tb=signature1234567890abcdefghijklmnopqrstuvwxyz";
    let median = time_median_per_call(30, || {
        let _ = black_box(DkimHeader::parse(black_box(header)));
    });
    // mini3, 2026-12-10: max of 5 runs 584 ns; budget 3x that
    let budget = Duration::from_nanos(1800);
    mailrs_perf_gate::under!("parse_realistic", median, budget);
}

#[test]
fn canonicalize_body_simple_under_budget() {
    let body = b"Hello world.\r\n\r\nThis is a test message.\r\n\r\n\r\n";
    let median = time_median_per_call(100, || {
        let _ = black_box(canonicalize_body(
            black_box(body),
            black_box(Canon::Simple),
            black_box(None),
        ));
    });
    // mini3, 2026-12-10: max of 5 runs 208 ns; budget 3x that
    let budget = Duration::from_nanos(630);
    mailrs_perf_gate::under!("canon_body/simple", median, budget);
}

#[test]
fn canonicalize_body_relaxed_under_budget() {
    let body = b"Hello   world.  \r\nLine\twith\ttabs   \r\n\r\n\r\n";
    let median = time_median_per_call(100, || {
        let _ = black_box(canonicalize_body(
            black_box(body),
            black_box(Canon::Relaxed),
            black_box(None),
        ));
    });
    // mini3, 2026-12-10: max of 5 runs 292 ns; budget 3x that
    let budget = Duration::from_nanos(880);
    mailrs_perf_gate::under!("canon_body/relaxed", median, budget);
}

#[test]
fn canonicalize_header_relaxed_under_budget() {
    let median = time_median_per_call(100, || {
        let _ = black_box(canonicalize_header(
            black_box("From"),
            black_box(" alice@example.com"),
            black_box(Canon::Relaxed),
        ));
    });
    // mini3, 2026-12-10: max of 5 runs 375 ns; budget 3x that
    let budget = Duration::from_nanos(1200);
    mailrs_perf_gate::under!("canon_header/relaxed", median, budget);
}
