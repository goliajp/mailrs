//! Retry deletion of unreferenced Maildir files after their folder is gone.

use std::collections::HashSet;
use std::io;

use super::PgMailboxStore;

impl PgMailboxStore {
    /// Accounts with committed folder removals whose bodies have not yet been checked.
    pub async fn pending_folder_cleanup(&self) -> Result<Vec<String>, sqlx::Error> {
        sqlx::query_scalar("SELECT DISTINCT user_address FROM folder_body_removals")
            .fetch_all(&self.pool)
            .await
    }

    /// Finish an account's pending folder removals. Other mailbox rows can
    /// still reference the same underlying file, even under a different flag
    /// suffix or a historical new/ or cur/ path.
    pub async fn finish_folder_cleanup(
        &self,
        user: &str,
        mut remove: impl FnMut(&str) -> io::Result<()> + Send,
    ) -> Result<(), sqlx::Error> {
        let mut tx = self.pool.begin().await?;
        sqlx::query("SELECT address FROM accounts WHERE address = $1 FOR NO KEY UPDATE")
            .bind(user)
            .fetch_optional(&mut *tx)
            .await?;
        let pending: Vec<String> = sqlx::query_scalar(
            "SELECT maildir_id FROM folder_body_removals WHERE user_address = $1 ORDER BY maildir_id FOR UPDATE",
        ).bind(user).fetch_all(&mut *tx).await?;
        if pending.is_empty() {
            return Ok(());
        }
        let retained: Vec<String> = sqlx::query_scalar(
            "SELECT DISTINCT m.maildir_id FROM messages m JOIN mailboxes b ON b.id = m.mailbox_id
             WHERE b.user_address = $1",
        )
        .bind(user)
        .fetch_all(&mut *tx)
        .await?;
        let retained: HashSet<_> = retained
            .iter()
            .filter_map(|s| mailrs_maildir::body_key(s))
            .collect();
        for file in &pending {
            let key = mailrs_maildir::body_key(file).ok_or_else(|| {
                io::Error::new(
                    io::ErrorKind::InvalidData,
                    "invalid pending Maildir reference",
                )
            })?;
            if !retained.contains(&key) {
                remove(file)?;
            }
        }
        // Only acknowledge the rows we locked. Another folder may have been
        // deleted while the filesystem work was in progress.
        sqlx::query(
            "DELETE FROM folder_body_removals WHERE user_address = $1 AND maildir_id = ANY($2)",
        )
        .bind(user)
        .bind(&pending)
        .execute(&mut *tx)
        .await?;
        tx.commit().await
    }
}
