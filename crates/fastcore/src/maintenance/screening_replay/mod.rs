//! Kevy mailbox reads for the shared, read-only screening replay.
mod reading;
#[cfg(test)]
mod tests;
use super::prelude::*;
pub(crate) use mailrs_core_routes::screening_replay::route as screening_replay_route;
use mailrs_core_routes::screening_replay::{ReplayMailbox, Scope};
use std::io;

impl ReplayMailbox for FastcoreState {
    fn replay_domains(&self) -> io::Result<Vec<String>> {
        Ok(self
            .mailbox
            .list_domains()?
            .into_iter()
            .map(|(name, _)| name.to_ascii_lowercase())
            .collect())
    }
    fn targets(&self) -> io::Result<Vec<(String, String)>> {
        super::fraud_rescan::snapshot(self)
    }
    fn sample(&self, user: &str, tid: &str) -> io::Result<Option<(bool, bool)>> {
        Ok(self.mailbox.get_thread_for_user(user, tid)?.map(|row| {
            (
                row.quarantined,
                mailrs_mailbox_kevy::scope::bucket_of(&row.category)
                    == mailrs_mailbox_kevy::scope::Bucket::Junk,
            )
        }))
    }
    fn visit(
        &self,
        user: &str,
        tid: &str,
        scope: Scope,
        judge: impl FnMut(&str, &[u8]) -> io::Result<()>,
    ) -> io::Result<()> {
        reading::visit(self, user, tid, scope, judge)
    }
    fn evidence(&self, mid: &str) -> io::Result<mailrs_intake::fraud_judge::Extracted> {
        super::fraud_rescan::extracted(self, mid)
    }
    fn authserv(&self) -> Option<&str> {
        self.authserv_id.as_deref()
    }
    fn fraud(&self) -> io::Result<mailrs_intake::fraud_judge::FraudJudge> {
        Ok(super::fraud_rescan::fraud_judge(self))
    }
}
