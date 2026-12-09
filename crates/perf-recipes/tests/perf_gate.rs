//! Perf regression gates for the inbound path's composition of stones.
//!
//! No single stone's gate measures the recipe an inbound SMTP delivery
//! follows: `smtp-proto` session + command parse → `maildir` delivery,
//! with the `rfc5322` lookups and the `dmarc` evaluation along the way.
//! If a workspace bump silently makes any of those slower in our actual
//! call shape, this gate catches it before deploy.
//!
//! These lived in the monolith's crate until 2026-09-29. There, the
//! release build of this one file also linked the monolith's binaries and
//! its dev-dependencies with fat LTO: a one-line change to a crate they
//! depend on cost the perf gates 358-388 s, against 9-18 s without it.
//!
//! Each test asserts a single budget, measured on the benchmark machine
//! mini3 under its bench lock. The budgets are intentionally
//! loose: this file's job is to catch **order-of-magnitude regressions**
//! (a dep upgrade that ships 5× slower without our noticing), not
//! micro-perf swings. Per-stone micro-perf is covered by each crate's
//! own `tests/perf_gate.rs` + `benches/`.
//!
//! # Release only
//!
//! Every budget here was derived from an optimised build, so asserting it
//! in a dev build measures the host rather than the code. Twenty other
//! `perf_gate.rs` files already carry this guard for that reason; this one
//! was missed, and `rfc5322_lookup_chain_under_budget` was the file's
//! zero-margin case. Its budget went 5 µs → 10 µs in 2026-05 to stop a
//! flake, but debug is roughly twice release, so the loosening cancelled
//! out exactly: measured **10.0 µs against a 10 µs budget**, failing one
//! run in three *in isolation, single-threaded* — a coin flip with no load
//! involved. The same test passes 5/5 in release.
//!
//! The numbers are deliberately left alone. `./scripts/perf-gates.sh`
//! runs `cargo test --release --workspace --test perf_gate`, and that
//! script is part of the deploy gate, so nothing here stops being checked
//! — it is checked in the profile the budgets belong to.
#![cfg(not(debug_assertions))]

use std::time::{Duration, Instant};

use mailrs_dmarc::{
    eval::{DkimSignatureResult, DmarcInput, SpfResult, evaluate},
    policy::DmarcPolicy,
};
use mailrs_maildir::Maildir;
use mailrs_rfc5322::Message;
use mailrs_smtp_proto::session::{Event, Session, SessionConfig};
use mailrs_smtp_proto::{Command, parse_command};

const HOSTNAME: &str = "mx.test.local";

/// Helper: run an SMTP envelope through the session machine in the shape
/// our real server does. Returns `true` when the session reached the
/// `NeedData` state. Doesn't actually deliver — that's the next test.
fn run_smtp_envelope(session: &mut Session) -> bool {
    for line in [
        "EHLO client.example",
        "MAIL FROM:<sender@example.com>",
        "RCPT TO:<recipient@example.com>",
        "DATA",
    ] {
        let cmd = parse_command(line).expect("parse_command");
        let event = session.handle_command(&cmd);
        if matches!(event, Event::NeedData { .. }) {
            return true;
        }
    }
    false
}

#[test]
fn smtp_envelope_dispatch_under_budget() {
    // per-envelope-only-no-DATA wall time, mean of 10k iterations
    let iterations = 10_000;
    let start = Instant::now();
    for _ in 0..iterations {
        let mut session = Session::new(HOSTNAME, SessionConfig::default());
        let reached_data = run_smtp_envelope(&mut session);
        std::hint::black_box(reached_data);
    }
    let elapsed = start.elapsed();
    let per_envelope = elapsed / iterations;
    // mini3, 2026-12-10: max of 15 runs 524 ns; budget 3x that
    mailrs_perf_gate::under!(
        "SMTP envelope dispatch",
        per_envelope,
        Duration::from_nanos(1600)
    );
}

#[test]
fn smtp_session_data_then_maildir_deliver_under_budget() {
    // full envelope + DATA + maildir deliver, mean of 1k messages; the
    // maildir write dominates and is filesystem-bound
    let tmpdir = tempfile::tempdir().expect("tempdir");
    let maildir =
        Maildir::create(tmpdir.path().to_str().expect("path utf8")).expect("Maildir::create");

    let body = b"From: alice@example.com\r\nTo: bob@example.com\r\nSubject: perf test\r\n\
                 Date: Mon, 23 May 2026 12:00:00 +0000\r\nMessage-ID: <abc@test>\r\n\r\n\
                 body bytes";

    let iterations = 1_000;
    let start = Instant::now();
    for _ in 0..iterations {
        let mut session = Session::new(HOSTNAME, SessionConfig::default());
        let reached = run_smtp_envelope(&mut session);
        assert!(reached, "session did not reach NeedData");
        maildir.deliver(body).expect("maildir.deliver");
    }
    let elapsed = start.elapsed();
    let per_msg = elapsed / iterations;
    // mini3, 2026-12-10: max of 15 runs 7.24 ms; budget 3x that
    let budget = Duration::from_millis(22);
    mailrs_perf_gate::under!("full SMTP→maildir per-msg", per_msg, budget);
}

#[test]
fn rfc5322_lookup_chain_under_budget() {
    // lazy header lookup the server performs on every inbound
    // message (Subject + From + Received chain probe + body offset)
    let raw = b"Received: from a.example by b.example with ESMTP id 1\r\n\
                Received: from b.example by mx.test with ESMTPS id 2\r\n\
                From: Alice <alice@example.com>\r\n\
                To: Bob <bob@example.com>\r\n\
                Subject: test\r\n\
                Date: Mon, 23 May 2026 12:00:00 +0000\r\n\
                Message-ID: <abc@example.com>\r\n\
                MIME-Version: 1.0\r\n\
                Content-Type: text/plain; charset=utf-8\r\n\
                \r\n\
                Hello world\r\n";

    let iterations = 10_000;
    let start = Instant::now();
    for _ in 0..iterations {
        let msg = Message::new(raw);
        std::hint::black_box(msg.header("Subject"));
        std::hint::black_box(msg.header("From"));
        std::hint::black_box(msg.body_offset());
        // Walk Received chain — this is the path the server uses for
        // loop detection (RFC 5321 §4.4).
        for h in msg.headers() {
            std::hint::black_box(h.value_str());
        }
    }
    let elapsed = start.elapsed();
    let per_lookup = elapsed / iterations;
    // mini3, 2026-12-10: max of 15 runs 212 ns; budget 3x that
    mailrs_perf_gate::under!(
        "rfc5322 lookup chain per-msg",
        per_lookup,
        Duration::from_nanos(640)
    );
}

#[test]
fn dmarc_evaluate_chain_under_budget() {
    // full DMARC eval the server does per-message:
    //   1. Parse the policy TXT record.
    //   2. Run align + eval given SPF/DKIM outcomes.
    let txt = "v=DMARC1; p=reject; sp=quarantine; adkim=s; aspf=r; \
               pct=100; rua=mailto:aggregate@example.com";

    let input = DmarcInput {
        from_domain: "example.com".into(),
        policy_domain: "example.com".into(),
        spf: Some(SpfResult {
            domain: "mail.example.com".into(),
            pass: true,
        }),
        dkim: vec![DkimSignatureResult {
            d_domain: "example.com".into(),
            pass: true,
        }],
    };

    let iterations = 10_000;
    let start = Instant::now();
    for _ in 0..iterations {
        let policy = DmarcPolicy::parse(txt).expect("DmarcPolicy::parse");
        let outcome = evaluate(&policy, &input);
        std::hint::black_box(outcome);
    }
    let elapsed = start.elapsed();
    let per_eval = elapsed / iterations;
    // mini3, 2026-12-10: max of 15 runs 548 ns; budget 3x that
    mailrs_perf_gate::under!(
        "DMARC eval chain per-msg",
        per_eval,
        Duration::from_nanos(1700)
    );
}

#[test]
fn smtp_command_parse_recipe_under_budget() {
    // parsing the 4 commands of a typical SMTP envelope: the wire-format
    // parse cost the server pays per inbound connection
    let envelope = [
        "EHLO mail.example.com",
        "MAIL FROM:<sender@example.com> SIZE=10240",
        "RCPT TO:<recipient1@example.com>",
        "RCPT TO:<recipient2@example.com>",
        "DATA",
    ];

    let iterations = 20_000;
    let start = Instant::now();
    for _ in 0..iterations {
        for line in &envelope {
            let parsed: Command = parse_command(line).expect("parse_command");
            std::hint::black_box(parsed);
        }
    }
    let elapsed = start.elapsed();
    let per_envelope = elapsed / iterations;
    // mini3, 2026-12-10: max of 15 runs 189 ns; budget 3x that
    mailrs_perf_gate::under!(
        "SMTP command-parse recipe per-envelope",
        per_envelope,
        Duration::from_nanos(570)
    );
}
