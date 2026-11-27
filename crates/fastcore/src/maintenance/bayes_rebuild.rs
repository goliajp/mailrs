//! Embedded mailbox reads for the shared classifier rebuild.
use crate::FastcoreState;
use mailrs_mailbox_kevy::{ListThreadsFilter, QuarantineScope};
use std::{collections::BTreeSet, io};

/// "Every row" for the held list: far above any account's count, and short
/// of the `offset + limit` sums the list takes, which `usize::MAX` would
/// overflow.
const EVERY: usize = 1 << 30;

impl mailrs_core_routes::bayes_rebuild::RebuildMailbox for FastcoreState {
    fn users(&self) -> io::Result<Vec<String>> {
        self.mailbox.list_account_addresses()
    }

    fn held(&self, user: &str) -> io::Result<BTreeSet<String>> {
        let filter = ListThreadsFilter {
            quarantine: QuarantineScope::Only,
            ..Default::default()
        };
        let (rows, _) = self
            .mailbox
            .list_threads_by_activity(user, &filter, 0, EVERY)?;
        Ok(rows.into_iter().map(|r| r.thread_id).collect())
    }

    fn owners(&self, tid: &str) -> std::io::Result<Vec<String>> {
        let mut out: Vec<String> = Vec::new();
        for (user, _) in self.mailbox.thread_message_owners(tid)? {
            if !out.contains(&user) {
                out.push(user);
            }
        }
        Ok(out)
    }

    fn raw(&self, user: &str, tid: &str) -> io::Result<Vec<Vec<u8>>> {
        Ok(crate::bayes_train::fetch_thread_raw(self, user, tid))
    }
}
