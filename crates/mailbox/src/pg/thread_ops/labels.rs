//! A reader's labels: `labels` holds the definitions, `thread_labels` which
//! conversations each is on.

use std::collections::HashMap;

use crate::labels::{Label, LabelError, label_color, label_name};
use crate::pg::PgMailboxStore;

/// A label operation refused, or the database failing.
#[derive(Debug, thiserror::Error)]
pub enum LabelDbError {
    /// The rules every core applies refused it.
    #[error(transparent)]
    Label(#[from] LabelError),
    /// The database failed.
    #[error(transparent)]
    Db(#[from] sqlx::Error),
}

type Row = (i64, String, String, i64);

fn label((id, name, color, created_at): Row) -> Label {
    Label {
        id: id.to_string(),
        name,
        color,
        created_at,
    }
}

impl PgMailboxStore {
    /// `user`'s labels, by name.
    pub async fn labels(&self, user: &str) -> Result<Vec<Label>, sqlx::Error> {
        let rows: Vec<Row> = sqlx::query_as(
            "SELECT id, name, color, created_at FROM labels WHERE account_address = $1",
        )
        .bind(user)
        .fetch_all(&self.pool)
        .await?;
        let mut out: Vec<Label> = rows.into_iter().map(label).collect();
        out.sort_by_key(|l| l.name.to_lowercase());
        Ok(out)
    }

    /// A new label; ids count up per user from 1, as the kevy store's do.
    pub async fn create_label(
        &self,
        user: &str,
        name: &str,
        color: &str,
        now: i64,
    ) -> Result<Label, LabelDbError> {
        let name = label_name(name)?;
        let color = label_color(color)?;
        let mut tx = self.pool.begin().await?;
        let id: i64 = sqlx::query_scalar(
            "INSERT INTO label_id_counters (account_address, last_id) VALUES ($1, 1)
             ON CONFLICT (account_address) DO UPDATE SET last_id = label_id_counters.last_id + 1
             RETURNING last_id",
        )
        .bind(user)
        .fetch_one(&mut *tx)
        .await?;
        // The counter row serializes creations for this account.
        let names: Vec<String> =
            sqlx::query_scalar("SELECT name FROM labels WHERE account_address = $1")
                .bind(user)
                .fetch_all(&mut *tx)
                .await?;
        let folded = name.to_lowercase();
        if names
            .iter()
            .any(|existing| existing.to_lowercase() == folded)
        {
            return Err(LabelError::Taken(name).into());
        }
        let row: Row = sqlx::query_as(
            "INSERT INTO labels (account_address, id, name, color, created_at)
             VALUES ($1, $2, $3, $4, $5) RETURNING id, name, color, created_at",
        )
        .bind(user)
        .bind(id)
        .bind(&name)
        .bind(&color)
        .bind(now)
        .fetch_one(&mut *tx)
        .await?;
        tx.commit().await?;
        Ok(label(row))
    }

    /// Rename or recolour; the id and what it is on stay.
    pub async fn update_label(
        &self,
        user: &str,
        id: &str,
        name: Option<&str>,
        color: Option<&str>,
    ) -> Result<Label, LabelDbError> {
        let id = label_id(id)?;
        let name = name.map(label_name).transpose()?;
        let color = color.map(label_color).transpose()?;
        let mut tx = self.pool.begin().await?;
        if let Some(candidate) = &name {
            // Serialize name checks with both creates and renames for this owner.
            sqlx::query(
                "SELECT last_id FROM label_id_counters WHERE account_address = $1 FOR UPDATE",
            )
            .bind(user)
            .fetch_optional(&mut *tx)
            .await?;
            let labels: Vec<(i64, String)> =
                sqlx::query_as("SELECT id, name FROM labels WHERE account_address = $1")
                    .bind(user)
                    .fetch_all(&mut *tx)
                    .await?;
            if !labels.iter().any(|(other, _)| *other == id) {
                return Err(LabelError::NotFound.into());
            }
            let folded = candidate.to_lowercase();
            if labels
                .iter()
                .any(|(other, name)| *other != id && name.to_lowercase() == folded)
            {
                return Err(LabelError::Taken(candidate.clone()).into());
            }
        }
        let row: Row = sqlx::query_as(
            "UPDATE labels SET name = COALESCE($3, name), color = COALESCE($4, color)
             WHERE account_address = $1 AND id = $2 RETURNING id, name, color, created_at",
        )
        .bind(user)
        .bind(id)
        .bind(name)
        .bind(color)
        .fetch_optional(&mut *tx)
        .await?
        .ok_or(LabelError::NotFound)?;
        tx.commit().await?;
        Ok(label(row))
    }

    /// The label and its applications; the mail stays. `false` when there
    /// was no such label.
    pub async fn delete_label(&self, user: &str, id: &str) -> Result<bool, LabelDbError> {
        let id = label_id(id)?;
        let mut tx = self.pool.begin().await?;
        sqlx::query("DELETE FROM thread_labels WHERE account_address = $1 AND label_id = $2")
            .bind(user)
            .bind(id)
            .execute(&mut *tx)
            .await?;
        let gone = sqlx::query("DELETE FROM labels WHERE account_address = $1 AND id = $2")
            .bind(user)
            .bind(id)
            .execute(&mut *tx)
            .await?;
        tx.commit().await?;
        Ok(gone.rows_affected() > 0)
    }

    /// Put label `id` on `thread_id`, or take it off. The caller checks the
    /// user is in the conversation.
    pub async fn set_label(
        &self,
        user: &str,
        id: &str,
        thread_id: &str,
        on: bool,
    ) -> Result<(), LabelDbError> {
        if !self.labels(user).await?.iter().any(|l| l.id == id) {
            return Err(LabelError::NotFound.into());
        }
        let sql = match on {
            true => {
                "INSERT INTO thread_labels (account_address, label_id, thread_id) VALUES ($1, $2, $3)
                 ON CONFLICT DO NOTHING"
            }
            false => {
                "DELETE FROM thread_labels WHERE account_address = $1 AND label_id = $2 AND thread_id = $3"
            }
        };
        sqlx::query(sql)
            .bind(user)
            .bind(label_id(id)?)
            .bind(thread_id)
            .execute(&self.pool)
            .await?;
        Ok(())
    }

    /// The conversations label `id` is on.
    pub async fn threads_with_label(
        &self,
        user: &str,
        id: &str,
    ) -> Result<Vec<String>, LabelDbError> {
        let rows: Vec<(String,)> = sqlx::query_as(
            "SELECT thread_id FROM thread_labels WHERE account_address = $1 AND label_id = $2",
        )
        .bind(user)
        .bind(label_id(id)?)
        .fetch_all(&self.pool)
        .await?;
        Ok(rows.into_iter().map(|(t,)| t).collect())
    }

    /// Every labelled conversation of `user` and its label ids.
    pub async fn labels_by_thread(
        &self,
        user: &str,
    ) -> Result<HashMap<String, Vec<String>>, sqlx::Error> {
        let rows: Vec<(String, i64)> = sqlx::query_as(
            "SELECT tl.thread_id, tl.label_id FROM thread_labels tl
               JOIN labels l ON l.account_address = tl.account_address AND l.id = tl.label_id
              WHERE tl.account_address = $1
              ORDER BY LOWER(l.name)",
        )
        .bind(user)
        .fetch_all(&self.pool)
        .await?;
        let mut out: HashMap<String, Vec<String>> = HashMap::new();
        for (tid, id) in rows {
            out.entry(tid).or_default().push(id.to_string());
        }
        Ok(out)
    }

    /// What IMAP shows under label `id`: the messages of the conversations
    /// it is on, other than those in the Trash, by row id.
    pub async fn labelled_messages(
        &self,
        user: &str,
        id: &str,
    ) -> Result<Vec<crate::types::MessageMeta>, LabelDbError> {
        let rows = sqlx::query_as::<_, (i64, i64, i32, String, String, String, String, i64, i32, i32, i64, String, String, String, i64)>(
            "SELECT m.id, m.mailbox_id, m.uid, m.maildir_id, m.sender, m.recipients, m.subject, m.date_epoch, m.size, m.flags, m.internal_date, m.message_id, m.in_reply_to, m.thread_id, m.modseq
               FROM messages m JOIN mailboxes mb ON mb.id = m.mailbox_id
              WHERE mb.user_address = $1
                AND m.thread_id IN (SELECT thread_id FROM thread_labels
                                     WHERE account_address = $1 AND label_id = $2)
                AND m.thread_id NOT IN (SELECT thread_id FROM trashed_conversations
                                         WHERE account_address = $1)
              ORDER BY m.id",
        )
        .bind(user)
        .bind(label_id(id)?)
        .fetch_all(&self.pool)
        .await?;
        Ok(rows
            .into_iter()
            .map(crate::pg::helpers::row_to_message_meta)
            .collect())
    }

    /// A conversation deleted for good leaves every label of `user`.
    pub async fn drop_thread_labels(&self, user: &str, thread_id: &str) -> Result<(), sqlx::Error> {
        sqlx::query("DELETE FROM thread_labels WHERE account_address = $1 AND thread_id = $2")
            .bind(user)
            .bind(thread_id)
            .execute(&self.pool)
            .await?;
        Ok(())
    }
}

/// Ids are decimal on the wire; anything else names no label.
fn label_id(id: &str) -> Result<i64, LabelError> {
    id.parse().map_err(|_| LabelError::NotFound)
}
