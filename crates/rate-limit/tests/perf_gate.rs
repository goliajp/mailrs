//! Performance regression gates. See [BUDGETS.md](../BUDGETS.md).
//!
//! Every gated path here runs on the inbound critical line — between
//! the TCP accept and the protocol greeting (SMTP `220` / IMAP `OK`).
//! Rate limiting that takes more than a few µs per check defeats the
//! point of rate limiting at all.
//!
//! Release only: `scripts/perf-gates.sh` runs these in the profile the budgets
//! were measured in. A debug build on another machine measures that machine.
#![cfg(not(debug_assertions))]

use std::hint::black_box;
use std::time::{Duration, Instant};

use mailrs_rate_limit::{
    Bucket, InMemoryRateLimitStore, RateLimitStore, TokenBucketConfig, evaluate_bucket,
};

const ITERS: usize = 100;
/// calls per sample where one call is shorter than the clock's resolution
const BATCH_ASYNC_HOT: u32 = 100;
const BATCH_COLD: u32 = 100;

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
fn evaluate_bucket_pure_math_under_budget() {
    let config = TokenBucketConfig {
        capacity: 10,
        refill_rate: 1.0,
    };
    let bucket = Bucket {
        tokens: 5.0,
        last_refill_unix_secs: 1_000_000,
    };
    let median = time_median_per_call(1000, || {
        black_box(evaluate_bucket(
            black_box(bucket),
            black_box(1_000_001),
            black_box(&config),
        ));
    });
    // Budget: 5 µs (~30× headroom over observed ~10 ns).
    let budget = Duration::from_micros(5);
    mailrs_perf_gate::under!("evaluate_bucket", median, budget);
}

#[test]
fn in_memory_check_hot_key_under_budget() {
    let store = InMemoryRateLimitStore::new(TokenBucketConfig {
        capacity: 1_000_000,
        refill_rate: 1_000_000.0,
    });
    // warm the entry once
    let _ = store.check_sync("hot-key");

    let median = time_median_per_call(100, || {
        black_box(store.check_sync(black_box("hot-key")));
    });
    // Budget: 30 µs (~30× headroom over observed ~1 µs on a hot key).
    // The DashMap entry-lock + the SystemTime::now() syscall dominate.
    let budget = Duration::from_micros(30);
    mailrs_perf_gate::under!(
        "InMemoryRateLimitStore::check_sync (hot key)",
        median,
        budget
    );
}

#[tokio::test]
async fn in_memory_check_async_hot_key_under_budget() {
    let store = InMemoryRateLimitStore::new(TokenBucketConfig {
        capacity: 1_000_000,
        refill_rate: 1_000_000.0,
    });
    // warm the entry once
    let _ = store.check("hot-key").await;

    let mut samples = Vec::with_capacity(ITERS);
    for _ in 0..ITERS {
        let start = Instant::now();
        for _ in 0..BATCH_ASYNC_HOT {
            black_box(store.check(black_box("hot-key")).await);
        }
        samples.push(start.elapsed() / BATCH_ASYNC_HOT);
    }
    samples.sort();
    let median = samples[ITERS / 2];

    // Budget: 50 µs (~30× headroom). Async wrapper adds ~1 µs of
    // boxed-future overhead on top of the sync path. The budget
    // ensures any future regression (e.g. allocating a fresh closure
    // per call, switching to an unbounded channel) is caught.
    let budget = Duration::from_micros(50);
    mailrs_perf_gate::under!(
        "InMemoryRateLimitStore::check (async hot key)",
        median,
        budget
    );
}

#[test]
fn in_memory_check_cold_key_under_budget() {
    // Cold-key path: each check is a fresh DashMap insert + String
    // allocation. Budgeted higher than hot-key because alloc dominates.
    let store = InMemoryRateLimitStore::new(TokenBucketConfig {
        capacity: 10,
        refill_rate: 1.0,
    });
    let keys: Vec<String> = (0..ITERS * BATCH_COLD as usize)
        .map(|i| format!("cold-{i}"))
        .collect();

    let mut samples = Vec::with_capacity(ITERS);
    for batch in keys.chunks(BATCH_COLD as usize) {
        let start = Instant::now();
        for k in batch {
            black_box(store.check_sync(black_box(k)));
        }
        samples.push(start.elapsed() / BATCH_COLD);
    }
    samples.sort();
    let median = samples[ITERS / 2];

    // Budget: 50 µs (~15× headroom over observed ~3 µs). Cold-key adds
    // String allocation + DashMap entry insertion (which may resize
    // the underlying shards). Real production traffic is mostly
    // hot-key after warm-up.
    let budget = Duration::from_micros(50);
    mailrs_perf_gate::under!(
        "InMemoryRateLimitStore::check_sync (cold key)",
        median,
        budget
    );
}
