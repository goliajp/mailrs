//! The sweep itself: walk the batch, judge each thread, answer the tally.

use super::*;

mod acting;
pub(crate) mod from_stored;
mod tally;

use acting::after_found;
use from_stored::{FromStored, Position};

/// One walk: what it judges with, and what it has counted so far.
struct Sweep<'a> {
    state: &'a Arc<FastcoreState>,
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
pub(crate) fn walk(
    state: &Arc<FastcoreState>,
    q: &RescanQuery,
    targets: Option<Vec<(String, String)>>,
    expected_version: Option<&str>,
    candidate: Option<&str>,
    hangup: &crate::maintenance::hangup::Hangup,
) -> std::io::Result<serde_json::Value> {
    let candidate = candidate
        .map(mailrs_fraud_lua::Rules::compile)
        .transpose()
        .map_err(std::io::Error::other)?;
    let policy = policy_from_env(state);
    // This deployment's own `authserv-id`, for telling its stamp from
    // a forwarder's — `None` when the process was not told, which the
    // reader logs.
    let our_stamp = our_authserv_id();
    // One connection for the whole sweep. The brand check needs to
    // know how familiar each sender's domain is, and connecting per
    // thread would be 34,000 connections.
    let hist = crate::live_sync::network_kevy_url()
        .and_then(|u| kevy_client::Connection::connect(&u).ok());
    if hist.is_none() {
        tracing::warn!(
            "fraud rescan: no network kevy — the brand check cannot tell a \
             familiar domain from a fresh one, so it will not fire"
        );
    }
    let targets = match targets {
        Some(targets) => targets,
        None => snapshot(state)?,
    };
    let mut sweep = Sweep {
        state,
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
        if walked >= q.limit || hangup.hung_up() {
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

impl Sweep<'_> {
    fn thread(&mut self, user: &str, tid: &str) {
        if let Err(error) = self.try_thread(user, tid) {
            tracing::error!(%error, %user, %tid, "fraud rescan could not read conversation");
            self.t.verdict_failed += 1;
        }
    }

    fn try_thread(&mut self, user: &str, tid: &str) -> std::io::Result<()> {
        use mailrs_core_routes::screening_replay::ReplayMailbox;
        let Some((held, junk)) = self.state.sample(user, tid)? else {
            self.t.no_file += 1;
            return Ok(());
        };
        let before = Position { held, junk };
        let Some((message_id, raw)) = try_newest_raw(self.state, user, tid)? else {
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
        // The count as it stands, **not** minus this message.
        //
        // It was minus one, reasoning that the sweep re-plays the
        // moment the mail arrived and its own arrival should not
        // make its sender look familiar. That is the wrong job:
        // a sweep is not a re-enactment, it is a fresh judgement
        // with everything known today. The subtraction only made
        // every domain one message less familiar than it is, and
        // on 2026-08-30 that pushed a legitimate sender off the
        // edge — `three` messages from `rooms-online.jp`, the
        // 三井住友銀行 appointment confirmations, read as `two`
        // and were held.
        //
        // A threshold with a subtraction under it is a different
        // threshold, and not the one the corpus was measured
        // against.
        let seen = mailrs_fraud_lua::stored::domain_seen(self.hist.as_mut(), &msg.from);
        // Read, not recorded. The sweep walks the same message
        // more than once over its life, and a set does not care
        // — but the live path is the one that owns the writing,
        // and a sweep that also wrote would make "how many
        // domains" depend on how often the sweep had run.
        let reply_rotation =
            mailrs_fraud_lua::stored::reply_rotation(&mut self.hist, &msg.host, &msg.reply_to);
        // the reader's history counts this message already: a sweep
        // reads stored mail
        let rel = mailrs_fraud_lua::stored::relation::relation(
            self.hist.as_mut(),
            user,
            &msg.from,
            &msg.reply_to,
            mailrs_fraud_lua::stored::relation::Counted::After,
        );
        // new as of when the message arrived, as `stored::judge_for` reads it
        let at = msg
            .arrived
            .unwrap_or_else(|| chrono::Utc::now().timestamp());
        let rel = mailrs_fraud::relation::Relation {
            account_changed: mailrs_fraud_lua::stored::relation::account_changed(
                self.hist.as_mut(),
                user,
                &msg.from,
                msg.account_keys(),
                at,
            ),
            ..rel
        };
        let novelty = mailrs_core_sidestate::families::domain_first::novelty(
            self.hist.as_mut(),
            &msg.host,
            &msg.link_hosts,
            at,
        );
        let new_qr_domain =
            mailrs_fraud_lua::stored::qr_domain::new_domain(self.hist.as_mut(), &msg, at);
        let facts = mailrs_fraud::Facts {
            novelty,
            new_qr_domain,
            ..msg.facts(seen, reply_rotation, rel)
        };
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
            let v = crate::ledger::judged_verdict(&findings, &scan.version, Vec::new());
            if let Err(e) = self.state.mailbox.record_verdict(user, &message_id, &v) {
                tracing::warn!(%user, error = %e, "fraud rescan: the ledger verdict was not recorded");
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
        match crate::hold_facts::may_hold_again(self.state, user, tid, msg.arrived) {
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
        self.act(user, tid, &message_id, &raw, &findings, &scan.version);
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
            Disposition::Release => {
                match crate::hold_facts::held_by_report(self.state, user, tid) {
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
                }
            }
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
        match self.state.mailbox.set_quarantined(user, tid, false) {
            Ok(_) => {
                self.t.released += 1;
                // under `system` and with the pack that let it go, so a
                // pack change that flips a conversation back and forth
                // can be seen
                if let Err(error) = crate::hold_facts::record_release(
                    self.state,
                    user,
                    tid,
                    crate::hold_facts::REJUDGE,
                    crate::hold_facts::SYSTEM,
                    version,
                    "",
                ) {
                    tracing::error!(%error, %user, %tid, "fraud rescan: the release was not recorded");
                }
            }
            Err(e) => tracing::warn!(err = %e, tid, "release failed"),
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
            match move_to_junk(self.state, user, tid) {
                Some(true) => self.t.scored_already_junk += 1,
                Some(false) => self.t.scored_moved += 1,
                None => {}
            }
        }
    }
}
