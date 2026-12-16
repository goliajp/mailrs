//! The bucketed failure windows.

use std::io;

use super::{BUCKETS, Ops, bucket_key};

pub(super) const GLOBAL: &str = "g";

pub(super) fn bucket_width(window_secs: u64) -> u64 {
    (window_secs / BUCKETS).max(1)
}

/// The keys holding the window that ends at `now`, current bucket first.
fn window_keys(scope: &str, window_secs: u64, now: u64) -> Vec<String> {
    let current = now / bucket_width(window_secs);
    (0..BUCKETS)
        .filter_map(|back| current.checked_sub(back))
        .map(|i| bucket_key(scope, i))
        .collect()
}

pub(super) fn window_count<O: Ops>(
    ops: &mut O,
    scope: &str,
    window_secs: u64,
    now: u64,
) -> io::Result<u64> {
    Ok(ops
        .counts(&window_keys(scope, window_secs, now))?
        .into_iter()
        .sum())
}

/// Count one failure in `scope`'s window and return the new total.
pub(super) fn count_failure<O: Ops>(
    ops: &mut O,
    scope: &str,
    window_secs: u64,
    now: u64,
) -> io::Result<u64> {
    let width = bucket_width(window_secs);
    ops.incr(&bucket_key(scope, now / width), window_secs + width)?;
    window_count(ops, scope, window_secs, now)
}
