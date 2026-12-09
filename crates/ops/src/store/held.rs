//! Notices held back while maintenance is on. Each is a fact, written as it
//! is held, so the summary sent when maintenance ends still lists them
//! after the daemon restarted in between.

use rusqlite::params;
use serde::{Deserialize, Serialize};

use super::{Result, Store};

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct HeldRow {
    pub rule: String,
    pub kind: String,
    pub severity: String,
    pub object: String,
    pub value: String,
    pub threshold: String,
    pub since: i64,
    /// When it was held.
    pub at: i64,
}

impl Store {
    pub fn record_held(&self, h: &HeldRow) -> Result<()> {
        self.conn().execute(
            "INSERT INTO maintenance_held_events (rule, kind, severity, object, value, threshold, since, at)
             VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8)",
            params![h.rule, h.kind, h.severity, h.object, h.value, h.threshold, h.since, h.at],
        )?;
        Ok(())
    }

    /// What was held from `since` on, oldest first: one stretch of
    /// maintenance when `since` is when it started.
    pub fn held_since(&self, since: i64) -> Result<Vec<HeldRow>> {
        self.held_between(since, i64::MAX)
    }

    /// What was held from `from` to `to`, both included, oldest first.
    pub fn held_between(&self, from: i64, to: i64) -> Result<Vec<HeldRow>> {
        let c = self.conn();
        let mut st = c.prepare(
            "SELECT rule, kind, severity, object, value, threshold, since, at
             FROM maintenance_held_events WHERE at >= ?1 AND at <= ?2 ORDER BY id",
        )?;
        let rows = st.query_map([from, to], |r| {
            Ok(HeldRow {
                rule: r.get(0)?,
                kind: r.get(1)?,
                severity: r.get(2)?,
                object: r.get(3)?,
                value: r.get(4)?,
                threshold: r.get(5)?,
                since: r.get(6)?,
                at: r.get(7)?,
            })
        })?;
        Ok(rows.collect::<std::result::Result<_, _>>()?)
    }

    /// The summary of the stretch that started at `started_at` was refused
    /// by every channel, `refused` times now; tried again at `retry_at`.
    pub fn held_summary_refused(
        &self,
        started_at: i64,
        ended_at: i64,
        refused: u32,
        retry_at: i64,
    ) -> Result<()> {
        self.conn().execute(
            "INSERT INTO held_summary_computed (started_at, ended_at, refused, retry_at)
             VALUES (?1, ?2, ?3, ?4)
             ON CONFLICT (started_at) DO UPDATE SET refused = ?3, retry_at = ?4",
            params![started_at, ended_at, refused, retry_at],
        )?;
        Ok(())
    }

    /// The summary of the stretch that started at `started_at` reached
    /// someone, or has nothing to say: nothing is awaited for it.
    pub fn held_summary_settled(&self, started_at: i64) -> Result<()> {
        self.conn().execute(
            "DELETE FROM held_summary_computed WHERE started_at = ?1",
            [started_at],
        )?;
        Ok(())
    }

    /// Refused summaries whose retry is due: `(started_at, ended_at,
    /// refused)`.
    pub fn held_summaries_due(&self, now: i64) -> Result<Vec<(i64, i64, u32)>> {
        let c = self.conn();
        let mut st = c.prepare(
            "SELECT started_at, ended_at, refused FROM held_summary_computed
             WHERE retry_at <= ?1 ORDER BY started_at",
        )?;
        let rows = st.query_map([now], |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)))?;
        Ok(rows.collect::<std::result::Result<_, _>>()?)
    }
}
