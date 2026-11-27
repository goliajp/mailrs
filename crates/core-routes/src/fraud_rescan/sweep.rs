//! The sweep itself: walk the batch, judge each thread, answer the tally.

use super::{Action, RescanHost, RescanQuery, sender_whitelisted};
use mailrs_fraud_lua::stored::{Reading, rescan_verdict};
use mailrs_intake::fraud_judge::{Disposition, disposition, junks_on_its_own};
use mailrs_intake::rejudge::{RejudgeStore, facts, holding};
use std::{collections::HashMap, sync::Arc};

const PAUSE_EVERY: u64 = 25;

mod acting;
pub(crate) mod from_stored;
mod tally;

use acting::after_found;
use from_stored::{FromStored, Position};

/// One walk: what it judges with, and what it has counted so far.
struct Sweep<'a, H: RescanHost> {
    state: &'a H,
    store: Arc<H::Store>,
    q: &'a RescanQuery,
    policy: &'a mailrs_fraud::Policy,
    our_stamp: Option<&'a str>,
    expected_version: Option<&'a str>,
    hist: Option<kevy_client::Connection>,
    /// A pack judged in place of the active one, for a dry run.
    candidate: Option<mailrs_fraud_lua::Rules>,
    t: Tally,
}

/// The counts and samples the answer reports.
#[derive(Default)]
struct Tally {
    found: u64,
    already_junk: u64,
    moved: u64,
    deleted: u64,
    held: u64,
    verdict_failed: u64,
    // Held by a rule that no longer holds. Counted separately from
    // `released` so a dry run says how many *would* be let go — a
    // single number could not be told apart from "none were".
    held_but_unreadable: u64,
    releasable: u64,
    released: u64,
    kept_released: u64,
    /// Held by a person's report and no longer by the rules: left held.
    kept_reported: u64,
    release_samples: Vec<serde_json::Value>,
    no_file: u64,
    // Which check fired, because "12 found" does not say whether the
    // one that needs an allow-list entry is among them.
    by_reason: HashMap<String, u64>,
    samples: Vec<serde_json::Value>,
    // Not held, but scored into Junk — kept apart from `found`, which
    // has always meant "hold-grade", so an old reading still compares.
    scored_found: u64,
    scored_moved: u64,
    scored_already_junk: u64,
    scored_whitelisted: u64,
    scored_by_reason: HashMap<String, u64>,
    scored_samples: Vec<serde_json::Value>,
    // where each conversation is stored now against where this walk puts it
    from_stored: FromStored,
    // shadow rules: conversations each one hit, and which, for measuring a
    // rule before it may act; nothing else in the walk reads them
    shadow_by_rule: HashMap<String, u64>,
    shadow_samples: Vec<serde_json::Value>,
}

/// Shadow hits kept as samples, per walk.
const SHADOW_SAMPLES: usize = 50;

/// Judge `targets` (or all), blocking: run it off the async runtime. The
/// background worker supplies an immutable batch and pins its rule version.
/// `candidate` is a pack's source to judge with instead of the active one.
pub fn walk<H: RescanHost>(
    state: &Arc<H>,
    q: &RescanQuery,
    targets: Option<Vec<(String, String)>>,
    expected_version: Option<&str>,
    candidate: Option<&str>,
    hung_up: impl Fn() -> bool,
) -> std::io::Result<serde_json::Value> {
    let candidate = candidate
        .map(mailrs_fraud_lua::Rules::compile)
        .transpose()
        .map_err(std::io::Error::other)?;
    let (policy, our_stamp, hist) = state.fraud()?.into_parts();
    if hist.is_none() {
        tracing::warn!(
            "fraud rescan: no network kevy — the brand check cannot tell a \
             familiar domain from a fresh one, so it will not fire"
        );
    }
    let targets = match targets {
        Some(targets) => targets,
        None => state.targets()?,
    };
    let mut sweep = Sweep {
        state: state.as_ref(),
        store: state.rejudge_store(),
        q,
        policy: &policy,
        our_stamp: our_stamp.as_deref(),
        expected_version,
        hist,
        candidate,
        t: Tally::default(),
    };

    let mut seen = 0u64;
    let mut walked = 0u64;
    let mut stopped_early = false;
    for (user, tid) in &targets {
        seen += 1;
        if seen <= q.skip {
            continue;
        }
        if walked >= q.limit || hung_up() {
            stopped_early = true;
            break;
        }
        walked += 1;
        if walked.is_multiple_of(PAUSE_EVERY) {
            std::thread::sleep(std::time::Duration::from_millis(q.pause_ms));
        }
        sweep.thread(user, tid);
    }

    let candidate = sweep.candidate.as_ref().map(|r| r.version().to_string());
    let mut answer = sweep.t.into_json(q, walked, stopped_early);
    answer["candidate"] = serde_json::json!(candidate);
    Ok(answer)
}

impl<H: RescanHost> Sweep<'_, H> {
    fn thread(&mut self, user: &str, tid: &str) {
        if let Err(error) = self.try_thread(user, tid) {
            tracing::error!(%error, %user, %tid, "fraud rescan could not read conversation");
            self.t.verdict_failed += 1;
        }
    }

    fn try_thread(&mut self, user: &str, tid: &str) -> std::io::Result<()> {
        let Some((held, junk)) = self.state.sample(user, tid)? else {
            self.t.no_file += 1;
            return Ok(());
        };
        let before = Position { held, junk };
        let Some((message_id, raw)) = self.state.newest_raw(user, tid)? else {
            self.t.no_file += 1;
            // A conversation with no file cannot be re-judged, so
            // it can never be released either — it stays hidden
            // whatever the rules say afterwards. Counted apart
            // from `no_file`, which otherwise folds that together
            // with the ordinary case of a thread that was not
            // held in the first place.
            if before.held {
                self.t.held_but_unreadable += 1;
            }
            return Ok(());
        };
        let evidence = self.state.evidence(&message_id)?;
        let msg =
            Reading::of(&raw, self.our_stamp, &evidence.texts).with_qr_urls(&evidence.qr_urls);
        self.judge(user, tid, before, message_id, raw, msg);
        Ok(())
    }

    fn judge(
        &mut self,
        user: &str,
        tid: &str,
        before: Position,
        message_id: String,
        raw: Vec<u8>,
        msg: Reading,
    ) {
        let facts = mailrs_fraud_lua::stored::stored_facts(
            &msg,
            &raw,
            Some((user, mailrs_fraud_lua::stored::relation::Counted::After)),
            self.policy,
            &mut self.hist,
        );
        let scan = match self.scan(&facts) {
            Ok(scan) => scan,
            Err(error) => {
                tracing::error!(%error, %user, %tid, "fraud rescan evaluation failed; leaving thread unchanged");
                self.t.verdict_failed += 1;
                return;
            }
        };
        if self
            .expected_version
            .is_some_and(|version| version != scan.version)
        {
            self.t.verdict_failed += 1;
            return;
        }
        for rule in &scan.shadow {
            *self.t.shadow_by_rule.entry(rule.clone()).or_default() += 1;
            if self.t.shadow_samples.len() < SHADOW_SAMPLES {
                self.t.shadow_samples.push(serde_json::json!({
                    "user": user,
                    "thread": tid,
                    "message_id": &message_id,
                    "rule": rule,
                }));
            }
        }
        let findings = scan.findings;
        // the rules' new view of the message, for the ledger: derived, and
        // written only when the sweep is applied
        if !self.q.dry_run {
            let v = mailrs_intake::ledger::judged_verdict(&findings, &scan.version, Vec::new());
            if let Err(e) = self.store.record_verdict(user, &message_id, &v) {
                self.t.verdict_failed += 1;
                tracing::warn!(%user, error = %e, "fraud rescan: the ledger verdict was not recorded");
                return;
            }
        }
        // The one definition of "this is held", shared with the
        // verdict this sweep is about to store. `findings.any()`
        // here and a score threshold there is what left 43 held
        // conversations carrying a verdict that said otherwise.
        if !mailrs_inbound::holds(&findings) {
            self.not_held(before, (user, tid), (&raw, &msg), &findings, &scan.version);
            return;
        }
        // A person released this conversation: what was already there
        // then stays released. Only a message that came after may hold
        // it again. A release by a rule change does not count here.
        match facts::may_hold_again(&*self.store, user, tid, msg.arrived) {
            Ok(true) => {}
            Ok(false) => {
                self.t.kept_released += 1;
                return;
            }
            Err(error) => {
                tracing::error!(%error, %user, %tid, "fraud rescan: the releases could not be read; leaving thread unchanged");
                self.t.verdict_failed += 1;
                return;
            }
        }
        self.t.found += 1;
        if let Some(after) = after_found(self.q.action, before) {
            self.t
                .from_stored
                .record((before, after), (user, tid), &msg.host, &findings.rules());
        }
        for r in findings.rules() {
            *self.t.by_reason.entry(r.to_string()).or_default() += 1;
        }
        if self.t.samples.len() < 25 {
            self.t.samples.push(serde_json::json!({
                "user": user,
                "thread": tid,
                "from": &msg.from,
                "reasons": findings.rules(),
                "score": findings.score(),
            }));
        }
        if self.q.dry_run {
            return;
        }
        self.act(
            (user, tid),
            &message_id,
            &raw,
            &findings,
            &scan.version,
            before,
        );
    }

    /// A thread the rules do not hold: release it, score it into Junk,
    /// or leave it.
    fn not_held(
        &mut self,
        before: Position,
        (user, tid): (&str, &str),
        (raw, msg): (&[u8], &Reading),
        findings: &mailrs_fraud::Findings,
        version: &str,
    ) {
        // **And release it if it is still held.** The sweep
        // that only ever adds is a sweep a rule change
        // cannot reach: when the two brand rules were
        // demoted to suspicion on 2026-08-30 — because
        // whether this deployment finds a sender familiar
        // may not be grounds for hiding their mail — thirty
        // conversations went on being hidden by a rule that
        // no longer holds anything, and nothing in the
        // system could have noticed.
        //
        // Safe to do automatically only for holds the rules
        // made: this sweep, `ingest.rs` acting on the verdict
        // the receive path stored, and the re-judge. A
        // person's scam report holds too, and that hold is a
        // person's judgement, so it is left for a person to
        // release (`hold_facts::held_by_report`).
        //
        // The version of this comment that shipped on
        // 2026-08-31 said the sweep was the only one. It was
        // written from a grep that missed `ingest.rs`, and it
        // is the reason held mail kept arriving unread: that
        // path holds and — until the same day — did not mark
        // read. A release path resting on "there is only one
        // writer" has to name them.
        match disposition(false, junks_on_its_own(findings), before.held) {
            Disposition::Release => match facts::held_by_report(&*self.store, user, tid) {
                Ok(false) => {}
                Ok(true) => {
                    self.t.kept_reported += 1;
                    return;
                }
                Err(error) => {
                    tracing::error!(%error, %user, %tid, "fraud rescan: the holds could not be read; leaving thread unchanged");
                    self.t.verdict_failed += 1;
                    return;
                }
            },
            Disposition::Junk => {
                self.score_into_junk(before, (user, tid), raw, msg, findings);
                return;
            }
            Disposition::Act | Disposition::Leave => return,
        }
        self.t.releasable += 1;
        // back to the bucket it was held from
        let after = Position {
            held: false,
            ..before
        };
        self.t
            .from_stored
            .record((before, after), (user, tid), &msg.host, &findings.rules());
        if self.t.release_samples.len() < 25 {
            self.t.release_samples.push(serde_json::json!({
                "user": user,
                "thread": tid,
                "from": &msg.from,
                "still_scored": findings.score(),
            }));
        }
        if self.q.dry_run {
            return;
        }
        match self.store.release(user, tid) {
            Ok(false) => self.t.verdict_failed += 1,
            Ok(true) => {
                self.t.released += 1;
                // under `system` and with the pack that let it go, so a
                // pack change that flips a conversation back and forth
                // can be seen
                if let Err(error) = facts::record_release(
                    &*self.store,
                    user,
                    tid,
                    facts::REJUDGE,
                    facts::SYSTEM,
                    version,
                    "",
                ) {
                    self.t.verdict_failed += 1;
                    tracing::error!(%error, %user, %tid, "fraud rescan: the release was not recorded");
                }
            }
            Err(e) => {
                self.t.verdict_failed += 1;
                tracing::warn!(err = %e, tid, "release failed");
            }
        }
    }

    fn score_into_junk(
        &mut self,
        before: Position,
        (user, tid): (&str, &str),
        raw: &[u8],
        msg: &Reading,
        findings: &mailrs_fraud::Findings,
    ) {
        // the receive path lets a whitelisted sender past
        // every score, so the sweep must not score them back
        if sender_whitelisted(&mut self.hist, user, raw) {
            self.t.scored_whitelisted += 1;
            return;
        }
        self.t.scored_found += 1;
        let after = Position {
            held: false,
            junk: true,
        };
        self.t
            .from_stored
            .record((before, after), (user, tid), &msg.host, &findings.rules());
        for r in findings.rules() {
            *self.t.scored_by_reason.entry(r.to_string()).or_default() += 1;
        }
        if self.t.scored_samples.len() < 25 {
            self.t.scored_samples.push(serde_json::json!({
                "user": user,
                "thread": tid,
                "from": &msg.from,
                "subject": &msg.subject,
                "reasons": findings.rules(),
                "score": findings.score(),
            }));
        }
        if !self.q.dry_run {
            match self.state.file_junk(user, tid) {
                Ok(true) if before.junk => self.t.scored_already_junk += 1,
                Ok(true) => self.t.scored_moved += 1,
                Ok(false) | Err(_) => self.t.verdict_failed += 1,
            }
        }
    }
}
