//! PostgreSQL mailbox reads for a screening replay on its blocking worker.
use std::io;

use mailrs_core_routes::screening_replay::{ReplayMailbox, Scope};
use mailrs_core_sidestate::NetKevy;
use mailrs_intake::fraud_judge::{Extracted, FraudJudge};
use tokio::runtime::Handle;

use super::CoreRpcState;

impl ReplayMailbox for CoreRpcState {
    fn replay_domains(&self) -> io::Result<Vec<String>> {
        let domains = Handle::current()
            .block_on(self.domain.list_domains())
            .map_err(|e| io::Error::other(e.to_string()))?;
        Ok(domains
            .into_iter()
            .map(|d| d.name.to_ascii_lowercase())
            .collect())
    }

    fn targets(&self) -> io::Result<Vec<(String, String)>> {
        let mut targets: Vec<(String, String)> = Handle::current()
            .block_on(
                sqlx::query_as(
                    "SELECT DISTINCT b.user_address,m.thread_id FROM messages m
             JOIN mailboxes b ON b.id=m.mailbox_id JOIN accounts a ON a.address=b.user_address
             WHERE a.deleted_at IS NULL",
                )
                .fetch_all(&self.pool),
            )
            .map_err(io::Error::other)?;
        targets.sort();
        Ok(targets)
    }

    fn sample(&self, user: &str, tid: &str) -> io::Result<Option<(bool, bool)>> {
        Handle::current()
            .block_on(self.mailbox.rejudge_conversation(user, tid))
            .map_err(io::Error::other)
    }

    fn visit(
        &self,
        user: &str,
        tid: &str,
        scope: Scope,
        mut judge: impl FnMut(&str, &[u8]) -> io::Result<()>,
    ) -> io::Result<()> {
        let rt = Handle::current();
        let rows: Vec<(String, String, i64)> = rt
            .block_on(
                sqlx::query_as(
                    "SELECT DISTINCT ON (m.message_id) m.message_id,m.maildir_id,m.date_epoch
             FROM messages m JOIN mailboxes b ON b.id=m.mailbox_id
             WHERE b.user_address=$1 AND m.thread_id=$2 AND m.maildir_id <> ''
             ORDER BY m.message_id,m.id",
                )
                .bind(user)
                .bind(tid)
                .fetch_all(&self.pool),
            )
            .map_err(io::Error::other)?;
        let store = crate::message_store::default_store();
        let mut read = |(mid, file, _): (String, String, i64)| {
            let (dir, id) = crate::body::locate(&self.maildir_root, user, &file)?;
            let raw = rt
                .block_on(store.fetch_indexed(&dir.path().to_string_lossy(), &id))?
                .ok_or_else(|| {
                    io::Error::new(io::ErrorKind::NotFound, "indexed message is missing")
                })?;
            judge(&mid, &raw)
        };
        match scope {
            Scope::All => rows.into_iter().try_for_each(read),
            Scope::Newest => {
                if let Some(row) = rows.into_iter().max_by_key(|r| r.2) {
                    read(row)?;
                }
                Ok(())
            }
        }
    }

    fn evidence(&self, mid: &str) -> io::Result<Extracted> {
        mailrs_intake::rejudge::RejudgeStore::extracted(&self.pg_core(), mid)
    }

    fn authserv(&self) -> Option<&str> {
        self.authserv_id.as_deref()
    }

    fn fraud(&self) -> io::Result<FraudJudge> {
        let accounts = Handle::current()
            .block_on(self.domain.list_accounts())
            .map_err(|e| io::Error::other(e.to_string()))?;
        let names = accounts
            .into_iter()
            .map(|a| a.display_name.trim().to_owned())
            .filter(|n| !n.is_empty())
            .collect();
        Ok(FraudJudge::new(
            mailrs_intake::scam_report::hold_rule::policy(names),
            self.authserv_id.clone(),
            self.net_conn(),
        ))
    }
}
