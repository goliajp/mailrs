//! A host grant stays auditable through a shared-log outage and a lost acknowledgement.
#![cfg(not(feature = "spg"))]

use crate::bootstrap_admin::grant_in;
use mailrs_core_sidestate::families::audit::AuditFact;
use mailrs_core_sidestate::keys::admin::AUDIT_LOG;

#[tokio::test]
async fn bootstrap_admin_recovers_shared_audit_delivery() {
    let (_db, pool) = super::real_pg_sync::start_pg().await;
    let (_kevy, url) = mailrs_test_docker::kevy::kevy_server().await;
    let a = "alice@example.test";
    sqlx::raw_sql("INSERT INTO domains (name) VALUES ('example.test');
        INSERT INTO accounts(address,domain) VALUES ('alice@example.test','example.test'),('bob@example.test','example.test');")
        .execute(&pool).await.unwrap();
    let mut c = kevy_client::Connection::connect(&url).unwrap();
    c.set(AUDIT_LOG, b"wrong type").unwrap();
    assert!(grant_in(&pool, &url, None, a).await.is_err());
    let payload: String =
        sqlx::query_scalar("SELECT payload FROM pending_host_audit WHERE address=$1")
            .bind(a)
            .fetch_one(&pool)
            .await
            .unwrap();
    let fact: AuditFact = serde_json::from_str(&payload).unwrap();
    assert_eq!(fact.target, a);
    c.del(&[AUDIT_LOG]).unwrap();
    grant_in(&pool, &url, None, a).await.unwrap();
    // As after the shared push succeeded but the SQL acknowledgement was lost.
    sqlx::query("INSERT INTO pending_host_audit(address,payload) VALUES ($1,$2)")
        .bind(a)
        .bind(&payload)
        .execute(&pool)
        .await
        .unwrap();
    grant_in(&pool, &url, None, a).await.unwrap();
    assert!(
        grant_in(&pool, &url, None, "bob@example.test")
            .await
            .is_err()
    );
    assert_eq!(c.lrange(AUDIT_LOG, 0, -1).unwrap(), [payload.as_bytes()]);
    for sql in [
        "SELECT count(*) FROM account_groups",
        "SELECT count(*) FROM audit_log WHERE actor='host' AND action='account.permissions_set'",
    ] {
        assert_eq!(
            sqlx::query_scalar::<_, i64>(sql)
                .fetch_one(&pool)
                .await
                .unwrap(),
            1
        );
    }
    assert_eq!(
        sqlx::query_scalar::<_, i64>("SELECT count(*) FROM pending_host_audit")
            .fetch_one(&pool)
            .await
            .unwrap(),
        0
    );
}
