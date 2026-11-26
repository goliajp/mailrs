//! Offline first-administrator setup. The relational grant and its durable
//! audit record commit together. A retry finishes publishing the same fact
//! to the shared audit view after a connection or process interruption.

use std::error::Error;
use std::path::Path;

use mailrs_core_sidestate::families::audit::{AuditFact, CAP};
use mailrs_core_sidestate::keys::admin::{AUDIT_LOG, AUDIT_LOG_COUNTER};
use sqlx::PgPool;

const ACTION: &str = "account.permissions_set";
const DETAIL: &str = "Granted the built-in global super group during administrator setup.";

/// Grant the first administrator, or finish a previous grant's audit delivery.
pub async fn grant(address: &str) -> Result<(), Box<dyn Error>> {
    let pool = PgPool::connect(&std::env::var("MAILRS_PG_URL")?).await?;
    let shared_url = std::env::var("MAILRS_KEVY_URL")?;
    let cache_dir = std::env::var_os("MAILRS_KEVY_DATA_DIR");
    grant_in(
        &pool,
        &shared_url,
        cache_dir.as_deref().map(Path::new),
        address,
    )
    .await
}

pub(crate) async fn grant_in(
    pool: &PgPool,
    shared_url: &str,
    cache_dir: Option<&Path>,
    address: &str,
) -> Result<(), Box<dyn Error>> {
    let mut tx = pool.begin().await?;
    // A different address racing for the first membership must see the winner.
    sqlx::query("LOCK TABLE account_groups IN SHARE ROW EXCLUSIVE MODE")
        .execute(&mut *tx)
        .await?;
    let account: Option<(bool, Option<i64>)> =
        sqlx::query_as("SELECT active, deleted_at FROM accounts WHERE address = $1 FOR UPDATE")
            .bind(address)
            .fetch_optional(&mut *tx)
            .await?;
    if account != Some((true, None)) {
        return Err("select an existing active mailbox with this exact address".into());
    }
    let group: i64 = sqlx::query_scalar(
        "SELECT g.id FROM groups g WHERE g.is_builtin AND g.domain IS NULL AND g.name = 'super'
         AND EXISTS (SELECT 1 FROM group_permissions p WHERE p.group_id = g.id) FOR UPDATE",
    )
    .fetch_optional(&mut *tx)
    .await?
    .ok_or("built-in super group is missing or empty")?;
    let revoked: bool = sqlx::query_scalar(
        "SELECT EXISTS(SELECT 1 FROM account_permission_overrides WHERE account_address = $1 AND NOT granted)",
    ).bind(address).fetch_one(&mut *tx).await?;
    if revoked {
        return Err("this mailbox has explicitly revoked permissions".into());
    }
    let member: bool = sqlx::query_scalar(
        "SELECT EXISTS(SELECT 1 FROM account_groups WHERE group_id = $1 AND account_address = $2)",
    )
    .bind(group)
    .bind(address)
    .fetch_one(&mut *tx)
    .await?;
    if !member {
        let occupied: bool =
            sqlx::query_scalar("SELECT EXISTS(SELECT 1 FROM account_groups WHERE group_id = $1)")
                .bind(group)
                .fetch_one(&mut *tx)
                .await?;
        if occupied {
            return Err("this installation already has an administrator".into());
        }
        let mut shared = kevy_client::Connection::connect(shared_url)?;
        if !matches!(&shared, kevy_client::Connection::Remote(_)) {
            return Err("the administrator audit view requires a network Kevy service".into());
        }
        let now = chrono::Utc::now().timestamp();
        let fact = AuditFact {
            id: shared.incr(AUDIT_LOG_COUNTER)?,
            occurred_at: now,
            recorded_at: now,
            actor: "host".into(),
            action: ACTION.into(),
            target: address.into(),
            detail: DETAIL.into(),
        };
        sqlx::query("INSERT INTO account_groups (account_address,group_id) VALUES ($1,$2)")
            .bind(address)
            .bind(group)
            .execute(&mut *tx)
            .await?;
        sqlx::query("INSERT INTO audit_log (actor,action,target,detail) VALUES ('host',$1,$2,$3)")
            .bind(ACTION)
            .bind(address)
            .bind(DETAIL)
            .execute(&mut *tx)
            .await?;
        sqlx::query("INSERT INTO pending_host_audit (address,payload) VALUES ($1,$2)")
            .bind(address)
            .bind(serde_json::to_string(&fact)?)
            .execute(&mut *tx)
            .await?;
        // The core is stopped for setup. Clear its persisted permission value
        // before committing, so it reads the new group when started again.
        if let Some(dir) = cache_dir {
            let cache = crate::kevy_store::open_store(Some(dir))?;
            cache.del(&[format!("perms:{address}").as_bytes()])?;
        }
    }
    tx.commit().await?;

    let mut delivery = pool.begin().await?;
    let pending: Option<String> =
        sqlx::query_scalar("SELECT payload FROM pending_host_audit WHERE address = $1 FOR UPDATE")
            .bind(address)
            .fetch_optional(&mut *delivery)
            .await?;
    if let Some(payload) = pending {
        let mut shared = kevy_client::Connection::connect(shared_url)?;
        let kevy_client::Connection::Remote(client) = &mut shared else {
            return Err("the administrator audit view requires a network Kevy service".into());
        };
        // Single-key script: a retry after the append but before the SQL
        // acknowledgement finds the exact same serialized fact in the list.
        let publish = b"if not redis.call('LPOS', KEYS[1], ARGV[1]) then
            local n = redis.call('LPUSH', KEYS[1], ARGV[1])
            if n > tonumber(ARGV[2]) then redis.call('LTRIM', KEYS[1], 0, tonumber(ARGV[3])) end
            end return 1";
        let reply = client.request_borrowed(&[
            b"EVAL",
            publish,
            b"1",
            AUDIT_LOG,
            payload.as_bytes(),
            (CAP + CAP / 10).to_string().as_bytes(),
            (CAP - 1).to_string().as_bytes(),
        ])?;
        if reply != kevy_client::Reply::Int(1) {
            return Err(format!(
                "shared audit delivery failed: {reply:?}; repeat setup for this address"
            )
            .into());
        }
        sqlx::query("DELETE FROM pending_host_audit WHERE address = $1")
            .bind(address)
            .execute(&mut *delivery)
            .await?;
    }
    delivery.commit().await?;
    Ok(())
}
