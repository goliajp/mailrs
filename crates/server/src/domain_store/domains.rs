//! Domain CRUD handlers.

use super::{Domain, DomainStore, Result};

impl DomainStore {
    pub async fn list_domains(&self) -> Result<Vec<Domain>> {
        let pool = self.pg()?;
        let rows = sqlx::query_as::<_, (String, i64)>(
            "SELECT name, EXTRACT(EPOCH FROM created_at)::bigint FROM domains WHERE is_hosted ORDER BY name",
        )
        .fetch_all(pool)
        .await?;

        Ok(rows
            .into_iter()
            .map(|(name, created_at)| Domain { name, created_at })
            .collect())
    }

    pub async fn add_domain(&self, name: &str, _now: i64) -> Result<()> {
        let pool = self.pg()?;
        sqlx::query("INSERT INTO domains (name) VALUES ($1) ON CONFLICT (name) DO UPDATE SET is_hosted = true, created_at = now() WHERE domains.is_hosted = false")
            .bind(name)
            .execute(pool)
            .await?;
        Ok(())
    }

    pub async fn remove_domain(&self, name: &str) -> Result<bool> {
        let pool = self.pg()?;
        // Accounts, stored mail, aliases and groups still reference this
        // domain. Stop advertising it for delivery without deleting their row.
        let res = sqlx::query("UPDATE domains SET is_hosted = false WHERE name = $1 AND is_hosted")
            .bind(name)
            .execute(pool)
            .await?;
        Ok(res.rows_affected() > 0)
    }
}
