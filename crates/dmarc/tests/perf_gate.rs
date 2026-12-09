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

use mailrs_dmarc::{DmarcResultRecord, extract_rua_from_dmarc_record, generate_dmarc_report_xml};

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

fn sample_results(n: usize) -> Vec<DmarcResultRecord> {
    (0..n)
        .map(|i| {
            DmarcResultRecord::new(
                format!("192.0.2.{}", i % 255),
                format!("sender{}.example.com", i % 10),
                if i % 3 == 0 { "fail" } else { "pass" },
                if i % 4 == 0 { "fail" } else { "pass" },
                "pass",
                "none",
            )
        })
        .collect()
}

#[test]
fn generate_dmarc_report_xml_n500_under_budget() {
    let results = sample_results(500);
    let median = time_median(|| {
        let _ = generate_dmarc_report_xml("Org", "a@x", "r", "example.com", 0, 86400, &results);
    });
    // mini3, 2026-12-10: max of 15 runs 144.9 µs; budget 3x that
    let budget = Duration::from_micros(440);
    mailrs_perf_gate::under!("generate_dmarc_report_xml(500)", median, budget);
}

#[test]
fn extract_rua_under_budget() {
    let typical = "v=DMARC1; p=quarantine; rua=mailto:dmarc@example.com; ruf=mailto:forensic@example.com; fo=1; pct=100; adkim=r; aspf=r";
    let median = time_median_per_call(100, || {
        let _ = black_box(extract_rua_from_dmarc_record(black_box(typical)));
    });
    // mini3, 2026-12-10: max of 5 runs 46 ns; budget is the 200 ns floor
    let budget = Duration::from_nanos(200);
    mailrs_perf_gate::under!("extract_rua", median, budget);
}
