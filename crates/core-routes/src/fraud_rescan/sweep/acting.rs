//! Around the walk's decision: where a conversation is stored, which
//! pack judges it, and carrying out the action on a held one.

use super::*;

impl<H: RescanHost> Sweep<'_, H> {
    /// The candidate's verdict when there is one, else the active pack's.
    pub(super) fn scan(
        &mut self,
        facts: &mailrs_fraud::Facts<'_>,
    ) -> Result<mailrs_fraud_lua::Scan, String> {
        let Some(rules) = self.candidate.as_mut() else {
            return mailrs_fraud_lua::scan(facts, self.policy);
        };
        let e = rules.classify(facts, self.policy);
        if !e.errors.is_empty() {
            return Err(format!("{:?}", e.errors));
        }
        Ok(mailrs_fraud_lua::Scan {
            findings: e.findings,
            version: rules.version().to_string(),
            shadow: e.shadow.iter().map(|f| f.rule.clone()).collect(),
        })
    }

    /// Carry out the requested action on a held thread.
    pub(super) fn act(
        &mut self,
        (user, tid): (&str, &str),
        message_id: &str,
        raw: &[u8],
        findings: &mailrs_fraud::Findings,
        rules_version: &str,
        before: Position,
    ) {
        let state = self.state;
        let t = &mut self.t;
        match self.q.action {
            Action::Junk => match state.file_junk(user, tid) {
                Ok(true) if before.junk => t.already_junk += 1,
                Ok(true) => t.moved += 1,
                Ok(false) | Err(_) => t.verdict_failed += 1,
            },
            Action::Hold => {
                let mut verdict = rescan_verdict(raw, findings);
                verdict.rules_version = rules_version.to_string();
                match holding::apply(
                    &*self.store,
                    user,
                    tid,
                    message_id,
                    &verdict,
                    facts::REJUDGE,
                ) {
                    Ok(changed) => t.held += u64::from(changed),
                    Err(error) => {
                        t.verdict_failed += 1;
                        tracing::error!(%error, %user, %tid, "fraud hold incomplete");
                    }
                }
            }
            Action::Delete => match state.delete_conversation(user, tid) {
                Ok(()) => t.deleted += 1,
                Err(e) => {
                    t.verdict_failed += 1;
                    tracing::warn!(err = %e, %user, %tid, "fraud rescan: delete failed");
                }
            },
        }
    }
}

/// Where the configured action puts a conversation the findings hold;
/// `None` when it deletes it.
pub(super) fn after_found(action: Action, before: Position) -> Option<Position> {
    match action {
        Action::Hold => Some(Position {
            held: true,
            ..before
        }),
        Action::Junk => Some(Position {
            junk: true,
            ..before
        }),
        Action::Delete => None,
    }
}
