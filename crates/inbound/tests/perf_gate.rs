//! Performance regression gates. See [BUDGETS.md](../BUDGETS.md).
//!
//! Every gated path here runs once per inbound message. The pipeline calls
//! `make_delivery_decision` (which calls `build_auth_header` internally) and
//! `ReceiveContext::to_pipeline_input` exactly once per receive transaction
//! — they sit on the hot path between SMTP DATA and the response code.

use std::hint::black_box;
use std::net::{IpAddr, Ipv4Addr};
use std::time::{Duration, Instant};

use async_trait::async_trait;
use mailrs_inbound::{
    AuthResult, AuthResults, DmarcPolicy, Pipeline, PipelineInput, ReceiveContext, Stage,
    StageOutcome, build_auth_header, format_auth_results_header, make_delivery_decision,
};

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

fn default_input() -> PipelineInput {
    PipelineInput {
        greylisted: false,
        auth: AuthResults {
            spf: "pass".into(),
            dkim: "pass".into(),
            arc: "none".into(),
            dmarc: "pass".into(),
            dmarc_policy: DmarcPolicy::Pass,
            dkim_signatures: Vec::new(),
        },
        virus_found: None,
        content_score: 1.5,
        format_score: 0.0,
        list_mail: false,
        matched_rules: vec!["missing_from".into(), "html_only_no_text".into()],
        ptr_score: 0.5,
        ai_score: 0.0,
        deception: mailrs_textguard::Deception::default(),
        fraud: mailrs_fraud::Findings::default(),
        spam_threshold: 5.0,
        hostname: "mx.example.com".into(),
        from_addr: String::new(),
        header_from_addr: String::new(),
        recipient_whitelist: std::collections::HashSet::new(),
        recipient_blacklist: std::collections::HashSet::new(),
        local_domains: std::collections::HashSet::new(),
        sender_allowed: false,
        own_mail: false,
    }
}

fn default_ctx() -> ReceiveContext {
    ReceiveContext::new(
        IpAddr::V4(Ipv4Addr::new(192, 0, 2, 1)),
        "client.example.com",
        "alice@example.com",
        "bob@example.com",
        b"From: alice@example.com\r\nSubject: Hi\r\n\r\nhello".to_vec(),
        "mx.example.com",
    )
}

#[test]
fn make_delivery_decision_accept_under_budget() {
    let input = default_input();
    let median = time_median_per_call(100, || {
        black_box(make_delivery_decision(black_box(&input)));
    });
    // Budget: 30 µs (~30× headroom). Observed P95 (dev): ~1.1 µs.
    let budget = Duration::from_micros(30);
    mailrs_perf_gate::under!("make_delivery_decision (Accept)", median, budget);
}

#[test]
fn make_delivery_decision_junk_under_budget() {
    let mut input = default_input();
    input.content_score = 4.0;
    input.ptr_score = 1.5; // total 5.5 ≥ 5.0
    let median = time_median_per_call(100, || {
        black_box(make_delivery_decision(black_box(&input)));
    });
    // Budget: 50 µs (~30× headroom). Observed P95 (dev): ~1.8 µs. Junk path
    // has extra format! for the reason string with score breakdown + rules.
    let budget = Duration::from_micros(50);
    mailrs_perf_gate::under!("make_delivery_decision (Junk)", median, budget);
}

#[test]
fn make_delivery_decision_dmarc_reject_under_budget() {
    let mut input = default_input();
    input.auth.dmarc_policy = DmarcPolicy::Reject;
    input.auth.dmarc = "fail".into();
    let median = time_median_per_call(100, || {
        black_box(make_delivery_decision(black_box(&input)));
    });
    // Budget: 30 µs (~25× headroom). Observed P95 (dev): ~1.3 µs. Reject
    // path still builds the auth_header even though it's not returned.
    let budget = Duration::from_micros(30);
    mailrs_perf_gate::under!("make_delivery_decision (Reject)", median, budget);
}

#[test]
fn build_auth_header_under_budget() {
    let median = time_median_per_call(100, || {
        black_box(build_auth_header(
            black_box("mx.example.com"),
            black_box("pass"),
            black_box("pass"),
            black_box("none"),
            black_box("pass"),
            black_box(None),
        ));
    });
    // Budget: 20 µs (~20× headroom). Observed P95 (dev): ~1.1 µs.
    let budget = Duration::from_micros(20);
    mailrs_perf_gate::under!("build_auth_header", median, budget);
}

#[test]
fn build_auth_header_with_reason_under_budget() {
    let median = time_median_per_call(100, || {
        black_box(build_auth_header(
            black_box("mx.example.com"),
            black_box("pass"),
            black_box("fail"),
            black_box("none"),
            black_box("fail"),
            black_box(Some("policy=reject")),
        ));
    });
    // Budget: 20 µs (~15× headroom). Observed P95 (dev): ~1.3 µs.
    let budget = Duration::from_micros(20);
    mailrs_perf_gate::under!("build_auth_header (with reason)", median, budget);
}

#[test]
fn format_auth_results_header_quadruple_under_budget() {
    let results = vec![
        AuthResult {
            method: "spf".into(),
            result: "pass".into(),
            reason: None,
        },
        AuthResult {
            method: "dkim".into(),
            result: "pass".into(),
            reason: None,
        },
        AuthResult {
            method: "arc".into(),
            result: "none".into(),
            reason: None,
        },
        AuthResult {
            method: "dmarc".into(),
            result: "pass".into(),
            reason: None,
        },
    ];
    let median = time_median_per_call(100, || {
        black_box(format_auth_results_header(
            black_box("mx.example.com"),
            black_box(&results),
        ));
    });
    // Budget: 20 µs (~30× headroom). Observed P95 (dev): ~0.7 µs.
    let budget = Duration::from_micros(20);
    mailrs_perf_gate::under!("format_auth_results_header", median, budget);
}

#[test]
fn receive_context_to_pipeline_input_under_budget() {
    let ctx = default_ctx();
    let median = time_median_per_call(100, || {
        black_box(ctx.to_pipeline_input(black_box(5.0)));
    });
    // Budget: 20 µs. Release P95 ~125 ns (≈30× headroom on release);
    // dev mode allocates ~5 short Strings and sub-µs scheduler noise
    // edges over a 5 µs budget intermittently. 20 µs still catches
    // order-of-magnitude regressions.
    let budget = Duration::from_micros(20);
    mailrs_perf_gate::under!("ReceiveContext::to_pipeline_input", median, budget);
}

// ===== Pipeline::run dispatch overhead =====
//
// Measures the framework cost of running a Pipeline end-to-end, isolated
// from real stage work. Each stage is a no-op `Continue`; the only thing
// this gate measures is the async dispatch + final
// `make_delivery_decision` call. Real-world `Pipeline::run` cost is
// dominated by the stage backends (DNS, ClamAV, LLM) and is owned by
// downstream consumers — not this crate.

struct NoopStage;

#[async_trait]
impl Stage for NoopStage {
    fn name(&self) -> &str {
        "noop"
    }
    async fn evaluate(&self, _ctx: &mut ReceiveContext) -> StageOutcome {
        StageOutcome::Continue
    }
}

#[tokio::test]
async fn pipeline_run_dispatch_overhead_under_budget() {
    let pipeline = Pipeline::builder()
        .add(NoopStage)
        .add(NoopStage)
        .add(NoopStage)
        .add(NoopStage)
        .build();

    let mut samples = Vec::with_capacity(ITERS);
    for _ in 0..ITERS {
        let mut ctx = default_ctx();
        let start = Instant::now();
        let _ = pipeline.run(&mut ctx).await;
        samples.push(start.elapsed());
    }
    samples.sort();
    let median = samples[ITERS / 2];

    // Budget: 100 µs (~30× headroom). Observed P95 (dev): ~3 µs for 4
    // no-op stages + the final make_delivery_decision call (which itself
    // is ~1 µs). The async dispatch through `Box<dyn Stage>` adds a few
    // hundred nanoseconds per stage. This budget ensures any future
    // framework-level regression (e.g. allocating per-stage on hot path,
    // adding a Mutex around shared state) is caught.
    let budget = Duration::from_micros(100);
    mailrs_perf_gate::under!("Pipeline::run dispatch", median, budget);
}

#[cfg(not(debug_assertions))]
/// The reported advance-fee letter, about 3 KB of flowed plain text.
fn advance_fee_letter() -> Vec<u8> {
    let mut raw = b"From: David Konczol <info@nexforce.in>\r\n\
Subject: RE: PARTNERSHIP PROPOSITION\r\n\
Content-Type: text/plain; charset=UTF-8; format=flowed\r\n\
\r\n"
        .to_vec();
    for _ in 0..12 {
        raw.extend_from_slice(
            b"The transaction pertains to an unclaimed savings deposit, and we \r\n\
have monitored the account fund for the past years without a claim.\r\n\
We ask for your Company's urgent consent to be in partnership.\r\n",
        );
    }
    raw.extend_from_slice(b"US$10,200,000.00 ... split equally, 50% apiece.\r\n");
    raw
}

#[cfg(not(debug_assertions))]
/// The worst case the reader allows: an HTML part past the read limit.
fn large_html() -> Vec<u8> {
    let mut raw = b"From: news <n@example.com>\r\n\
Content-Type: text/html; charset=UTF-8\r\n\
\r\n"
        .to_vec();
    while raw.len() < 300 * 1024 {
        raw.extend_from_slice(
            b"<p>Revenue grew to <b>$57 million</b>, 90% of the total&nbsp;this year.</p>\r\n",
        );
    }
    raw
}

// release only: the budget is an optimised build's, see scripts/perf-gates.sh
#[cfg(not(debug_assertions))]
#[test]
fn offers_the_reader_a_sum_letter_under_budget() {
    let raw = advance_fee_letter();
    let parsed = mailrs_mime::parse(&raw);
    let median = time_median(|| {
        std::hint::black_box(mailrs_inbound::body::offers_the_reader_a_sum(&parsed));
    });
    // Budget: 150 µs, 3× the worst P95 seen on a loaded dev machine
    // (10–50 µs). The text is re-decoded and lowercased; parsing is the
    // caller's and is not in this number.
    let budget = Duration::from_micros(150);
    mailrs_perf_gate::under!("offers_the_reader_a_sum (letter)", median, budget);
}

#[cfg(not(debug_assertions))]
#[test]
fn offers_the_reader_a_sum_large_html_under_budget() {
    let raw = large_html();
    let parsed = mailrs_mime::parse(&raw);
    let median = time_median(|| {
        std::hint::black_box(mailrs_inbound::body::offers_the_reader_a_sum(&parsed));
    });
    // Budget: 3.5 ms, 3× the observed P95 (~1.1 ms). The read stops
    // at `READ_LIMIT`, so this is the ceiling for any message size.
    let budget = Duration::from_micros(3_500);
    mailrs_perf_gate::under!("offers_the_reader_a_sum (300 KiB html)", median, budget);
}

#[cfg(not(debug_assertions))]
/// The letter reported on 2026-10-23, its paragraph repeated eight times.
fn line_request_letter() -> Vec<u8> {
    let mut raw = "From: =?utf-8?B?6b2L6JekIOecnw==?= <ptvmfekd@nogz.cn>\r\n\
Content-Type: text/html; charset=UTF-8\r\n\
\r\n\
<HTML><BODY>"
        .as_bytes()
        .to_vec();
    for _ in 0..8 {
        raw.extend_from_slice(
            "<SPAN style='FONT-SIZE: 15px; LINE-HEIGHT: 1.5'>お疲れ様です。メールを受け取った後、\
今後の業務連絡をより効率的に行うため、</SPAN><BR>"
                .as_bytes(),
        );
    }
    raw.extend_from_slice(
        "ご自身の個人LINEのQRコードまでこのメールアドレス宛に返信してください。</BODY></HTML>\r\n"
            .as_bytes(),
    );
    raw
}

#[cfg(not(debug_assertions))]
/// The worst text for the request check: one sentence of `line qr`
/// repeated to the read limit, every word a candidate.
fn line_qr_flood() -> Vec<u8> {
    let mut raw =
        b"From: x <x@example.com>\r\nContent-Type: text/plain; charset=UTF-8\r\n\r\n".to_vec();
    while raw.len() < 300 * 1024 {
        raw.extend_from_slice("line qr あなた 返信 ".as_bytes());
    }
    raw
}

#[cfg(not(debug_assertions))]
#[test]
fn asks_for_the_readers_line_letter_under_budget() {
    let raw = line_request_letter();
    let parsed = mailrs_mime::parse(&raw);
    let median = time_median(|| {
        std::hint::black_box(mailrs_inbound::body::asks_for_the_readers_line(&parsed));
    });
    // Budget: 50 µs, 3× the worst P95 seen on a dev machine (9–16 µs).
    let budget = Duration::from_micros(50);
    mailrs_perf_gate::under!("asks_for_the_readers_line (letter)", median, budget);
}

#[cfg(not(debug_assertions))]
#[test]
fn asks_for_the_readers_line_flood_under_budget() {
    let raw = line_qr_flood();
    let parsed = mailrs_mime::parse(&raw);
    let median = time_median(|| {
        std::hint::black_box(mailrs_inbound::body::asks_for_the_readers_line(&parsed));
    });
    // Budget: 21 ms, 3× the observed P95 (~6.8 ms). Every word is a
    // candidate and the read stops at `READ_LIMIT`, so this is the
    // ceiling for any message.
    let budget = Duration::from_millis(21);
    mailrs_perf_gate::under!("asks_for_the_readers_line (300 KiB flood)", median, budget);
}

#[cfg(not(debug_assertions))]
/// A phishing page the size of the one reported: a few styled paragraphs
/// and two links.
fn link_letter() -> Vec<u8> {
    let mut raw =
        b"From: x <x@example.com>\r\nContent-Type: text/html; charset=us-ascii\r\n\r\n<html><body>"
            .to_vec();
    for _ in 0..12 {
        raw.extend_from_slice(
            b"<p align=\"center\" style='color: rgb(34, 34, 34); font-family: \"Segoe UI\";'>\
<span style='color: rgb(0, 0, 0); font-size: 16px;'>Your password for lihao@golia.jp is about to expire soon.</span></p>",
        );
    }
    raw.extend_from_slice(
        b"<a style=\"color: aliceblue;\" href=\"https://webmail-oauth.example.net/vrill/auth[[random_digits(8)]]\">Keep Current Password</a>\
You may visit&nbsp;<a href=\"https://webmail-oauth.example.net/x\">www. golia.jp /lihao@golia.jp/check-activity/</a></body></html>\r\n",
    );
    raw
}

#[cfg(not(debug_assertions))]
/// The worst body for the link readers: links to the read limit, each
/// showing an address with a path and going where it says, so neither
/// reader can stop early.
fn link_flood() -> Vec<u8> {
    let mut raw =
        b"From: x <x@example.com>\r\nContent-Type: text/html; charset=us-ascii\r\n\r\n".to_vec();
    while raw.len() < 600 * 1024 {
        raw.extend_from_slice(b"<a href=\"https://golia.jp/news/1\">golia.jp/news/1</a> ");
    }
    raw
}

#[cfg(not(debug_assertions))]
#[test]
fn link_readers_letter_under_budget() {
    let raw = link_letter();
    let parsed = mailrs_mime::parse(&raw);
    let median = time_median(|| {
        std::hint::black_box(mailrs_inbound::body::shown_links(&parsed));
        std::hint::black_box(mailrs_inbound::body::link_has_kit_placeholder(&parsed));
    });
    // Budget: 30 µs, 3× the worst P95 seen on a dev machine (5.6–8.7 µs).
    let budget = Duration::from_micros(30);
    mailrs_perf_gate::under!("link readers (letter)", median, budget);
}

#[cfg(not(debug_assertions))]
#[test]
fn link_readers_flood_under_budget() {
    let raw = link_flood();
    let parsed = mailrs_mime::parse(&raw);
    let median = time_median(|| {
        std::hint::black_box(mailrs_inbound::body::shown_links(&parsed));
        std::hint::black_box(mailrs_inbound::body::link_has_kit_placeholder(&parsed));
    });
    // Budget: 18 ms, 3× the observed P95 (~5.8 ms). Both readers stop at
    // `READ_LIMIT`, so this is the ceiling for any message.
    let budget = Duration::from_millis(18);
    mailrs_perf_gate::under!("link readers (600 KiB flood)", median, budget);
}
