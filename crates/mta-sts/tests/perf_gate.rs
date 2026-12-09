//! Perf regression gates for the mailrs-mta-sts parsers + enforce fn.
//!
//! Budgets are measured on the benchmark machine mini3 under its bench lock.
//!
//! Release only: `scripts/perf-gates.sh` runs these in the profile the budgets
//! were measured in. A debug build on another machine measures that machine.
#![cfg(not(debug_assertions))]

use std::time::{Duration, Instant};

use mailrs_mta_sts::{Policy, PolicyMode, StsRecord, enforce, mx_matches};

fn time<F: Fn()>(iterations: u32, f: F) -> Duration {
    for _ in 0..16 {
        f();
    }
    let start = Instant::now();
    for _ in 0..iterations {
        f();
    }
    start.elapsed() / iterations
}

#[test]
fn parse_sts_record_under_budget() {
    let txt = "v=STSv1; id=20200101T000000Z";
    let per = time(10_000, || {
        let _ = std::hint::black_box(StsRecord::parse(std::hint::black_box(txt)).unwrap());
    });
    // mini3, 2026-12-10: max of 15 runs 70 ns; budget 3x that
    let b = Duration::from_nanos(210);
    mailrs_perf_gate::under!("StsRecord::parse", per, b);
}

#[test]
fn parse_policy_under_budget() {
    let p = "version: STSv1\nmode: enforce\nmx: mail.example.com\nmx: backup.example.com\nmx: *.mx.example.net\nmax_age: 604800\n";
    let per = time(10_000, || {
        let _ = std::hint::black_box(Policy::parse(std::hint::black_box(p)).unwrap());
    });
    // mini3, 2026-12-10: max of 15 runs 291 ns; budget 3x that
    let b = Duration::from_nanos(880);
    mailrs_perf_gate::under!("Policy::parse", per, b);
}

#[test]
fn mx_matches_under_budget() {
    let per = time(10_000, || {
        let _ = std::hint::black_box(mx_matches(
            std::hint::black_box("mx1.example.com"),
            std::hint::black_box("*.example.com"),
        ));
    });
    // mini3, 2026-12-10: max of 15 runs 125 ns; budget 3x that
    let b = Duration::from_nanos(380);
    mailrs_perf_gate::under!("mx_matches wildcard", per, b);
}

#[test]
fn enforce_under_budget() {
    let p = Policy {
        mode: PolicyMode::Enforce,
        mx: vec![
            "mail.example.com".into(),
            "backup.example.com".into(),
            "*.mx.example.net".into(),
        ],
        max_age: 604_800,
    };
    let per = time(10_000, || {
        let _ = std::hint::black_box(enforce(
            std::hint::black_box(&p),
            std::hint::black_box("primary.mx.example.net"),
        ));
    });
    // mini3, 2026-12-10: max of 15 runs 209 ns; budget 3x that
    let b = Duration::from_nanos(630);
    mailrs_perf_gate::under!("enforce 3-mx last-match", per, b);
}
