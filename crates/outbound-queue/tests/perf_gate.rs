//! Performance regression gates. See [BUDGETS.md](../BUDGETS.md).
//!
//! DKIM signing is intentionally NOT gated here — RSA signing in debug
//! mode is 50-100× slower than release, which would make a wall-clock
//! budget either useless or require running tests in `--release`. The
//! criterion bench in `benches/core.rs` covers that path; this file
//! enforces the cheap algorithmic paths only.
//!
//! Release only: `scripts/perf-gates.sh` runs these in the profile the budgets
//! were measured in. A debug build on another machine measures that machine.
#![cfg(not(debug_assertions))]

use std::hint::black_box;
use std::time::{Duration, Instant};

use mailrs_outbound_queue::dsn::format_dsn;
use mailrs_outbound_queue::mta_sts::mx_matches_policy;
use mailrs_outbound_queue::queue::is_hard_bounce;
use mailrs_outbound_queue::retry::{retry_delay_secs, should_bounce};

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
fn retry_delay_full_sequence_under_budget() {
    let median = time_median_per_call(1000, || {
        for attempt in 0..10 {
            let _ = black_box(retry_delay_secs(black_box(attempt)));
        }
    });
    // mini3, 2026-12-10: max of 15 runs 12 ns; budget is the 200 ns floor
    let budget = Duration::from_nanos(200);
    mailrs_perf_gate::under!("retry_delay_secs(0..10)", median, budget);
}

#[test]
fn should_bounce_full_sequence_under_budget() {
    let median = time_median_per_call(1000, || {
        for attempt in 0..10 {
            let _ = black_box(should_bounce(black_box(attempt), black_box(5)));
        }
    });
    // mini3, 2026-12-10: max of 15 runs 3 ns; budget is the 200 ns floor
    let budget = Duration::from_nanos(200);
    mailrs_perf_gate::under!("should_bounce(0..10, 5)", median, budget);
}

// ===== MTA-STS MX-pattern matcher =====
//
// `mx_matches_policy` runs once per outbound delivery (post cache-miss
// or per-MX during enforcement). Two shapes matter: an exact match
// against a single pattern (cheap path) and a wildcard match against a
// multi-pattern policy (the realistic worst case for big providers like
// Google / Microsoft). Both are pure string ops — `to_lowercase()` + a
// linear scan with `ends_with`/`==` per pattern.

#[test]
fn mx_matches_policy_exact_x100_under_budget() {
    // Single call sits below the timer floor (<100 ns), so batch 100 per
    // sample to get a stable measurement. Realistic load: a delivery
    // worker processing a queue burst can run this hundreds of times in
    // quick succession across distinct destinations.
    let policy: [&str; 1] = ["mail.example.com"];
    let median = time_median(|| {
        for _ in 0..100 {
            let _ = mx_matches_policy("mail.example.com", &policy);
        }
    });
    // mini3, 2026-12-10: max of 15 runs 4709 ns; budget 3x that
    let budget = Duration::from_micros(15);
    mailrs_perf_gate::under!("mx_matches_policy (exact x100)", median, budget);
}

#[test]
fn mx_matches_policy_wildcard_against_five_patterns_under_budget() {
    // Realistic shape: Google's MTA-STS policy has both an exact entry and
    // a wildcard; large providers list 3-5 patterns total.
    let policy: [&str; 5] = [
        "primary.mx.example.com",
        "secondary.mx.example.com",
        "tertiary.mx.example.com",
        "*.mx.example.com",
        "*.mail.protection.example.net",
    ];
    let median = time_median_per_call(100, || {
        // Match against the wildcard (the 4th pattern) — forces the matcher
        // to walk past the three exact patterns first.
        black_box(mx_matches_policy(
            black_box("mx1.mx.example.com"),
            black_box(&policy),
        ));
    });
    // mini3, 2026-12-10: max of 5 runs 63 ns; budget is the 200 ns floor
    let budget = Duration::from_nanos(200);
    mailrs_perf_gate::under!("mx_matches_policy (wildcard x5)", median, budget);
}

// ===== is_hard_bounce — per-failed-delivery classifier =====
//
// Called by the delivery worker every time the remote MX rejects a
// message, to decide whether the row flips to Bounced (5xx — permanent)
// or stays Failed for retry (4xx — temporary). Pure string trim +
// prefix check.
#[test]
fn is_hard_bounce_x100_under_budget() {
    // Batched (100×) to clear the timer floor; per-call cost is ~3 ns
    // (trim + prefix check on a short string).
    let median = time_median_per_call(100, || {
        for _ in 0..100 {
            // realistic shape — a 5xx response with extended status code
            black_box(is_hard_bounce(black_box(
                "550 5.1.1 <bob@example.com> user unknown",
            )));
        }
    });
    // mini3, 2026-12-10: max of 15 runs 131 ns; budget 3x that
    let budget = Duration::from_nanos(400);
    mailrs_perf_gate::under!("is_hard_bounce x100", median, budget);
}

// ===== format_dsn — per-bounce DSN body builder =====
//
// `format_dsn` runs once per bounced delivery to produce the RFC 3464
// multipart DSN body that gets re-enqueued to the original sender. It
// does include one `chrono::Utc::now()` call (for the Date/Message-ID
// headers) — that's a syscall + format on every invocation, so the
// budget includes its cost.
#[test]
fn format_dsn_under_budget() {
    let median = time_median(|| {
        let _ = format_dsn(
            "mx.example.com",
            "alice@example.com",
            "bob@remote.example.org",
            "550 5.1.1 <bob@remote.example.org> user unknown",
            Some("original-msg-abc@example.com"),
        );
    });
    // mini3, 2026-12-10: max of 15 runs 6292 ns; budget 3x that
    let budget = Duration::from_micros(19);
    mailrs_perf_gate::under!("format_dsn", median, budget);
}
