use crate::pg::{BackendDb, PgMailboxStore};
use crate::types::Mailbox;

impl PgMailboxStore {
    /// create a mailbox, returns it if already exists
    pub async fn create_mailbox(&self, user: &str, name: &str) -> Result<Mailbox, sqlx::Error> {
        if let Some(existing) = self.get_mailbox(user, name).await? {
            return Ok(existing);
        }
        let mut tx = self.pool.begin().await?;
        Self::insert_mailbox(&mut tx, user, name).await?;
        tx.commit().await?;
        self.get_mailbox(user, name)
            .await?
            .ok_or(sqlx::Error::RowNotFound)
    }

    /// IMAP names are resolved without ASCII case distinctions on this server.
    pub async fn create_imap_folder(&self, user: &str, name: &str) -> Result<bool, sqlx::Error> {
        Ok(self.ensure_imap_folder(user, name).await?.1)
    }

    /// The catalog spelling used by IMAP and incoming filing rules, and whether it was created.
    pub async fn ensure_imap_folder(
        &self,
        user: &str,
        name: &str,
    ) -> Result<(String, bool), sqlx::Error> {
        let mut tx = self.pool.begin().await?;
        sqlx::query("SELECT address FROM accounts WHERE address = $1 FOR UPDATE")
            .bind(user)
            .fetch_one(&mut *tx)
            .await?;
        let names: Vec<String> =
            sqlx::query_scalar("SELECT name FROM mailboxes WHERE user_address = $1")
                .bind(user)
                .fetch_all(&mut *tx)
                .await?;
        if let Some(existing) = names.into_iter().find(|n| n.eq_ignore_ascii_case(name)) {
            return Ok((existing, false));
        }
        let inserted = Self::insert_mailbox(&mut tx, user, name).await?;
        tx.commit().await?;
        Ok((name.to_owned(), inserted))
    }

    async fn insert_mailbox(
        tx: &mut sqlx::Transaction<'_, BackendDb>,
        user: &str,
        name: &str,
    ) -> Result<bool, sqlx::Error> {
        // Retain the high-water mark across folder deletes. A rollback also
        // rolls back the reservation, since no client could have observed it.
        let generation: i64 = sqlx::query_scalar(
            "INSERT INTO mailbox_generations (user_address, last_value) VALUES ($1,$2)
             ON CONFLICT (user_address) DO UPDATE
             SET last_value = GREATEST(mailbox_generations.last_value + 1, EXCLUDED.last_value)
             RETURNING last_value",
        )
        .bind(user)
        .bind(chrono::Utc::now().timestamp().max(1))
        .fetch_one(&mut **tx)
        .await?;
        let uidvalidity = u32::try_from(generation)
            .map_err(|_| sqlx::Error::Protocol("IMAP UIDVALIDITY exhausted".into()))?;
        let result = sqlx::query(
            "INSERT INTO mailboxes (user_address, name, uidvalidity) VALUES ($1, $2, $3)
             ON CONFLICT DO NOTHING",
        )
        .bind(user)
        .bind(name)
        .bind(uidvalidity as i32)
        .execute(&mut **tx)
        .await?;
        Ok(result.rows_affected() == 1)
    }

    /// Look up a mailbox by owner address and name. Returns `None` if no
    /// such mailbox exists.
    pub async fn get_mailbox(
        &self,
        user: &str,
        name: &str,
    ) -> Result<Option<Mailbox>, sqlx::Error> {
        let row = sqlx::query_as::<_, (i64, String, String, i32, i32, i64)>(
            "SELECT id, user_address, name, uidvalidity, uidnext, highest_modseq
             FROM mailboxes WHERE user_address = $1 AND name = $2",
        )
        .bind(user)
        .bind(name)
        .fetch_optional(&self.pool)
        .await?;

        Ok(row.map(|r| Mailbox {
            id: r.0,
            user: r.1,
            name: r.2,
            uidvalidity: r.3 as u32,
            uidnext: r.4 as u32,
            highest_modseq: r.5 as u64,
        }))
    }

    /// Look up a mailbox by its primary key. Returns `None` if no such
    /// mailbox exists.
    pub async fn get_mailbox_by_id(&self, id: i64) -> Result<Option<Mailbox>, sqlx::Error> {
        let row = sqlx::query_as::<_, (i64, String, String, i32, i32, i64)>(
            "SELECT id, user_address, name, uidvalidity, uidnext, highest_modseq
             FROM mailboxes WHERE id = $1",
        )
        .bind(id)
        .fetch_optional(&self.pool)
        .await?;

        Ok(row.map(|r| Mailbox {
            id: r.0,
            user: r.1,
            name: r.2,
            uidvalidity: r.3 as u32,
            uidnext: r.4 as u32,
            highest_modseq: r.5 as u64,
        }))
    }

    /// List every mailbox owned by `user`, ordered by name.
    pub async fn list_mailboxes(&self, user: &str) -> Result<Vec<Mailbox>, sqlx::Error> {
        let rows = sqlx::query_as::<_, (i64, String, String, i32, i32, i64)>(
            "SELECT id, user_address, name, uidvalidity, uidnext, highest_modseq
             FROM mailboxes WHERE user_address = $1 ORDER BY name",
        )
        .bind(user)
        .fetch_all(&self.pool)
        .await?;

        Ok(rows
            .into_iter()
            .map(|r| Mailbox {
                id: r.0,
                user: r.1,
                name: r.2,
                uidvalidity: r.3 as u32,
                uidnext: r.4 as u32,
                highest_modseq: r.5 as u64,
            })
            .collect())
    }

    /// Delete a mailbox and every message inside it. Returns `true` when a
    /// mailbox row was removed.
    pub async fn delete_mailbox(&self, user: &str, name: &str) -> Result<bool, sqlx::Error> {
        self.delete_folder_row(user, name, None).await
    }

    /// Delete the mailbox a protocol session resolved, only while it still
    /// owns this name. A concurrently recreated mailbox has a different ID.
    pub async fn delete_folder_row(
        &self,
        user: &str,
        name: &str,
        expected_id: Option<i64>,
    ) -> Result<bool, sqlx::Error> {
        let mut tx = self.pool.begin().await?;
        sqlx::query("SELECT address FROM accounts WHERE address = $1 FOR NO KEY UPDATE")
            .bind(user)
            .fetch_optional(&mut *tx)
            .await?;
        // Pin this folder's identity through the cascade. A concurrent rename
        // or delivery must finish first or observe the deletion.
        let folder: Option<(i64,)> = sqlx::query_as(
            "SELECT id FROM mailboxes WHERE user_address = $1 AND name = $2 AND ($3::bigint IS NULL OR id = $3) FOR UPDATE",
        )
        .bind(user)
        .bind(name)
        .bind(expected_id)
        .fetch_optional(&mut *tx)
        .await?;
        let Some((id,)) = folder else {
            return Ok(false);
        };
        let mids: Vec<String> =
            sqlx::query_scalar("SELECT DISTINCT message_id FROM messages WHERE mailbox_id = $1")
                .bind(id)
                .fetch_all(&mut *tx)
                .await?;
        sqlx::query(
            "INSERT INTO folder_body_removals (user_address, maildir_id)
             SELECT $1, maildir_id FROM messages WHERE mailbox_id = $2
             ON CONFLICT DO NOTHING",
        )
        .bind(user)
        .bind(id)
        .execute(&mut *tx)
        .await?;
        sqlx::query("DELETE FROM mailboxes WHERE id = $1")
            .bind(id)
            .execute(&mut *tx)
            .await?;

        if !mids.is_empty() {
            for table in [
                "ledger_links",
                "ledger_files",
                "ledger_verdicts",
                "ledger_messages",
            ] {
                sqlx::query(&format!(
                    "DELETE FROM {table} AS facts WHERE facts.user_address = $1
                     AND facts.message_id = ANY($2)
                     AND NOT EXISTS (SELECT 1 FROM messages m
                         JOIN mailboxes b ON b.id = m.mailbox_id
                         WHERE b.user_address = facts.user_address AND m.message_id = facts.message_id)"
                ))
                .bind(user)
                .bind(&mids)
                .execute(&mut *tx)
                .await?;
            }
        }
        tx.commit().await?;
        Ok(true)
    }

    /// Rename the mailbox and its descendants in one transaction. Message rows
    /// keep their mailbox IDs and their original on-disk body references.
    pub async fn rename_mailbox(
        &self,
        user: &str,
        old_name: &str,
        new_name: &str,
    ) -> Result<bool, sqlx::Error> {
        let mut tx = self.pool.begin().await?;
        // Serialize the namespace with IMAP CREATE, including a destination
        // name for which there is no mailbox row to lock yet.
        let account: Option<String> =
            sqlx::query_scalar("SELECT address FROM accounts WHERE address = $1 FOR UPDATE")
                .bind(user)
                .fetch_optional(&mut *tx)
                .await?;
        if account.is_none() {
            return Ok(false);
        }
        let rows: Vec<(i64, String)> = sqlx::query_as(
            "SELECT id, name FROM mailboxes WHERE user_address = $1 ORDER BY id FOR UPDATE",
        )
        .bind(user)
        .fetch_all(&mut *tx)
        .await?;
        let changes = crate::hierarchy::rename(&rows, old_name, new_name)
            .map_err(|reason| sqlx::Error::Protocol(reason.into()))?;
        if changes.is_empty() {
            return Ok(false);
        }
        for (id, name) in changes {
            sqlx::query("UPDATE mailboxes SET name = $2 WHERE id = $1")
                .bind(id)
                .bind(name)
                .execute(&mut *tx)
                .await?;
        }
        tx.commit().await?;
        Ok(true)
    }

    /// create default mailboxes (INBOX, Sent, Drafts, Trash, Junk) if they don't exist
    pub async fn ensure_default_mailboxes(&self, user: &str) -> Result<(), sqlx::Error> {
        for name in &["INBOX", "Sent", "Drafts", "Trash", "Junk"] {
            self.create_mailbox(user, name).await?;
        }
        Ok(())
    }

    /// count (total, unseen) messages in a mailbox
    /// unseen excludes spam/scam to stay consistent with conversation view
    pub async fn mailbox_status(&self, mailbox_id: i64) -> Result<(u32, u32), sqlx::Error> {
        let total: (i64,) = sqlx::query_as("SELECT COUNT(*) FROM messages WHERE mailbox_id = $1")
            .bind(mailbox_id)
            .fetch_one(&self.pool)
            .await?;
        let unseen: (i64,) = sqlx::query_as(
            "SELECT COUNT(*) FROM messages WHERE mailbox_id = $1 AND (flags & 1) = 0 \
             AND NOT EXISTS (SELECT 1 FROM email_analysis ea WHERE ea.message_id = messages.id AND ea.category IN ('spam', 'scam'))",
        )
        .bind(mailbox_id)
        .fetch_one(&self.pool)
        .await?;
        Ok((total.0 as u32, unseen.0 as u32))
    }
}
