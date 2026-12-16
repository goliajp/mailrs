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

use mailrs_clean::{clean_email_html, detect_bulk_sender, split_quoted_content};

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

const MARKETING_HTML: &str = r#"<html><head><style>body{font-family:sans-serif}</style></head><body>
<table width="600"><tr><td style="background:#fff;padding:20px">
  <h1>Big Sale</h1>
  <p>Save up to 50%! <a href="https://shop.example.com">Shop now</a></p>
  <img src="https://tracker.mailchimp.com/track/pixel.gif?id=abc" width="1" height="1" />
  <div style="display:none">Spam keyword harvesting block</div>
  <p><a href="https://example.com/unsubscribe">Unsubscribe</a></p>
</td></tr></table></body></html>"#;

const QUOTED_REPLY: &str = "Sounds good, see you then.

On Wed, May 20, 2026 at 9:00 AM, Bob <bob@example.com> wrote:
> Could we shift the meeting to 10am?
> Thanks, Bob
>
> > Sure, originally planned 9am.
> > -- alice";

#[test]
fn clean_email_html_marketing_under_budget() {
    let median = time_median(|| {
        let _ = clean_email_html(MARKETING_HTML);
    });
    // mini3, 2026-12-10: max of 15 runs 25.4 µs; budget 3x that
    let budget = Duration::from_micros(77);
    mailrs_perf_gate::under!("clean_email_html", median, budget);
}

#[test]
fn detect_bulk_sender_under_budget() {
    let headers = "From: news@example.com\r\nList-Id: <news.example.com>\r\nList-Unsubscribe: <mailto:unsub@x>\r\n";
    let median = time_median_per_call(1000, || {
        let _ = black_box(detect_bulk_sender(black_box(headers)));
    });
    // mini3, 2026-12-10: max of 5 runs 19 ns; budget is the 200 ns floor
    let budget = Duration::from_nanos(200);
    mailrs_perf_gate::under!("detect_bulk_sender", median, budget);
}

#[test]
fn split_quoted_content_under_budget() {
    let median = time_median_per_call(100, || {
        let _ = black_box(split_quoted_content(black_box(QUOTED_REPLY)));
    });
    // mini3, 2026-12-10: max of 5 runs 301 ns; budget 3x that
    let budget = Duration::from_nanos(910);
    mailrs_perf_gate::under!("split_quoted_content", median, budget);
}
