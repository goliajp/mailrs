//! Regression budgets for `mailrs-imap-codec`. See BUDGETS.md.
//!
//! Release only: `scripts/perf-gates.sh` runs these in the profile the budgets
//! were measured in. A debug build on another machine measures that machine.
#![cfg(not(debug_assertions))]

use bytes::BytesMut;
use mailrs_imap_codec::ImapCodec;
use std::hint::black_box;
use std::time::{Duration, Instant};
use tokio_util::codec::Decoder;

const ITERS: usize = 200;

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
fn decode_login_under_budget() {
    let median = time_median_per_call(300, || {
        let mut codec = ImapCodec::new();
        let mut buf = BytesMut::from(&b"a001 LOGIN user pass\r\n"[..]);
        let _ = black_box(codec.decode(black_box(&mut buf)));
    });
    // mini3, 2026-12-10: max of 5 runs 28 ns; budget is the 200 ns floor
    mailrs_perf_gate::under!("ImapCodec::decode", median, Duration::from_nanos(200));
}

#[test]
fn decode_literal_100k_under_budget() {
    // 100 KB literal-mode decode — the APPEND / FETCH BODY[…] hot
    // path for large attachments.
    let mut payload = vec![b'x'; 102_400];
    payload.extend_from_slice(b"\r\n");
    let median = time_median(|| {
        let mut codec = ImapCodec::new();
        codec.expect_literal(102_400);
        let mut buf = BytesMut::from(payload.as_slice());
        let _ = codec.decode(&mut buf);
    });
    // mini3, 2026-12-10: max of 15 runs 4167 ns; budget 3x that
    mailrs_perf_gate::under!(
        "ImapCodec::decode literal/100k",
        median,
        Duration::from_micros(13)
    );
}
