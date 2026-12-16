//! Budget assertions for the `perf_gate.rs` tests.
//!
//! Every macro records its reading before it asserts, so a run keeps the
//! number whether the gate passed or failed. With `PERF_GATE_READINGS`
//! set to a file path, each reading is appended to that file as one line:
//!
//! ```text
//! <crate>\t<name>\t<measured>\t<budget>\t<unit>
//! ```
//!
//! Durations are written in nanoseconds with the unit `ns`. Without the
//! variable nothing is recorded. libtest captures the output of passing
//! tests, which is why the reading goes to a file rather than stdout.

use std::fmt::Display;
use std::io::Write;
use std::time::Duration;

/// Appends one reading to the file named by `PERF_GATE_READINGS`, if set.
pub fn record(krate: &str, name: &str, measured: &dyn Display, budget: &dyn Display, unit: &str) {
    let Some(path) = std::env::var_os("PERF_GATE_READINGS") else {
        return;
    };
    let line = format!("{krate}\t{name}\t{measured}\t{budget}\t{unit}\n");
    // one write_all per line, so parallel test threads do not interleave
    std::fs::OpenOptions::new()
        .create(true)
        .append(true)
        .open(&path)
        .and_then(|mut f| f.write_all(line.as_bytes()))
        .unwrap_or_else(|e| panic!("write perf reading to {}: {e}", path.display()));
}

/// Records a `Duration` reading in nanoseconds.
pub fn record_duration(krate: &str, name: &str, measured: Duration, budget: Duration) {
    record(krate, name, &measured.as_nanos(), &budget.as_nanos(), "ns");
}

/// Records a `Duration` reading without asserting; for callers that
/// collect violations and report them together.
#[macro_export]
macro_rules! record {
    ($name:expr, $measured:expr, $budget:expr $(,)?) => {{
        let name: &str = &$name;
        let measured: ::std::time::Duration = $measured;
        let budget: ::std::time::Duration = $budget;
        $crate::record_duration(env!("CARGO_PKG_NAME"), name, measured, budget);
    }};
}

/// Records a `Duration` reading, then asserts `measured < budget`.
#[macro_export]
macro_rules! under {
    ($name:expr, $measured:expr, $budget:expr $(,)?) => {{
        let name: &str = &$name;
        let measured: ::std::time::Duration = $measured;
        let budget: ::std::time::Duration = $budget;
        $crate::record_duration(env!("CARGO_PKG_NAME"), name, measured, budget);
        assert!(measured < budget, "{name} {measured:?} > {budget:?}");
    }};
}

/// Records an `f64` reading, then asserts `measured < budget`.
#[macro_export]
macro_rules! under_f64 {
    ($name:expr, $measured:expr, $budget:expr, $unit:expr $(,)?) => {{
        let name: &str = &$name;
        let measured: f64 = $measured;
        let budget: f64 = $budget;
        let unit: &str = $unit;
        $crate::record(env!("CARGO_PKG_NAME"), name, &measured, &budget, unit);
        assert!(
            measured < budget,
            "{name} {measured} {unit} > {budget} {unit}"
        );
    }};
}

/// Records an `f64` reading, then asserts `measured > budget`.
#[macro_export]
macro_rules! over_f64 {
    ($name:expr, $measured:expr, $budget:expr, $unit:expr $(,)?) => {{
        let name: &str = &$name;
        let measured: f64 = $measured;
        let budget: f64 = $budget;
        let unit: &str = $unit;
        $crate::record(env!("CARGO_PKG_NAME"), name, &measured, &budget, unit);
        assert!(
            measured > budget,
            "{name} {measured} {unit} < {budget} {unit}"
        );
    }};
}
