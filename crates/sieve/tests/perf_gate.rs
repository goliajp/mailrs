//! Regression budgets for `mailrs-sieve`. See BUDGETS.md.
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

use mailrs_sieve::{compile_sieve, evaluate_sieve};
use std::time::{Duration, Instant};

const ITERS: usize = 100;
const SCRIPT: &str = "require \"fileinto\";\nkeep;";
const MSG: &[u8] = b"From: a@example.com\r\n\r\nbody";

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

#[test]
fn compile_sieve_under_budget() {
    let median = time_median(|| {
        let _ = compile_sieve(SCRIPT);
    });
    // mini3, 2026-12-10: max of 5 runs 1583 ns; budget 3x that
    mailrs_perf_gate::under!("compile_sieve", median, Duration::from_nanos(4800));
}

#[test]
fn evaluate_sieve_under_budget() {
    let compiled = compile_sieve(SCRIPT).expect("compile");
    let median = time_median(|| {
        let _ = evaluate_sieve(&compiled, MSG);
    });
    // mini3, 2026-12-10: max of 5 runs 1541 ns; budget 3x that
    mailrs_perf_gate::under!("evaluate_sieve", median, Duration::from_nanos(4700));
}
