//! The SQL core creates its schema on an empty database, leaves a current
//! one alone, and refuses one it cannot place — on both engines.

use crate::pg::BackendPool;
use crate::pg_schema::{SCHEMA_VERSION, ensure};

#[cfg(feature = "spg")]
async fn empty_db() -> (Box<dyn std::any::Any + Send>, BackendPool) {
    use spg_sqlx::SpgPoolExt;
    let pool = spg_sqlx::SpgPool::connect_in_memory().await.expect("spg");
    (Box::new(()), pool)
}

#[cfg(not(feature = "spg"))]
async fn empty_db() -> (Box<dyn std::any::Any + Send>, BackendPool) {
    let (container, pool) = super::real_pg_sync::empty_pg().await;
    (Box::new(container), pool)
}

async fn version(pool: &BackendPool) -> i32 {
    let (v,): (i32,) = sqlx::query_as("SELECT MAX(version) FROM schema_version")
        .fetch_one(pool)
        .await
        .expect("schema_version");
    v
}

#[tokio::test]
async fn an_empty_database_gets_the_schema_once() {
    let (_db, pool) = empty_db().await;
    ensure(&pool).await.expect("create");
    assert_eq!(version(&pool).await, SCHEMA_VERSION);
    let (n,): (i64,) = sqlx::query_as("SELECT COUNT(*) FROM accounts")
        .fetch_one(&pool)
        .await
        .expect("accounts exists");
    assert_eq!(n, 0);
    ensure(&pool).await.expect("a current schema is left alone");
    assert_eq!(version(&pool).await, SCHEMA_VERSION);
}

#[tokio::test]
async fn a_database_it_cannot_place_is_refused() {
    let (_db, pool) = empty_db().await;
    sqlx::raw_sql("CREATE TABLE accounts (address TEXT)")
        .execute(&pool)
        .await
        .expect("seed");
    let e = ensure(&pool).await.expect_err("tables without a version");
    assert!(e.contains("no schema_version"), "{e}");

    sqlx::raw_sql(&format!(
        "CREATE TABLE schema_version (version INTEGER NOT NULL); \
         INSERT INTO schema_version (version) VALUES ({})",
        SCHEMA_VERSION + 1
    ))
    .execute(&pool)
    .await
    .expect("seed");
    let e = ensure(&pool).await.expect_err("a newer database");
    assert!(e.contains("newer than this binary"), "{e}");
}

#[tokio::test]
async fn a_version_70_database_gains_an_empty_attachment_backlog() {
    let (_db, pool) = empty_db().await;
    ensure(&pool).await.unwrap();
    sqlx::raw_sql("DROP TABLE attachment_text_backlog; UPDATE schema_version SET version=70")
        .execute(&pool)
        .await
        .unwrap();
    ensure(&pool).await.unwrap();
    let rows: (i64,) = sqlx::query_as("SELECT COUNT(*) FROM attachment_text_backlog")
        .fetch_one(&pool)
        .await
        .unwrap();
    assert_eq!(rows.0, 0);
    assert_eq!(version(&pool).await, SCHEMA_VERSION);
}

#[tokio::test]
async fn version_74_adds_the_pending_body_queue() {
    let (_db, pool) = empty_db().await;
    ensure(&pool).await.unwrap();
    sqlx::raw_sql("DROP TABLE folder_body_removals; UPDATE schema_version SET version=74")
        .execute(&pool)
        .await
        .unwrap();
    ensure(&pool).await.unwrap();
    let (pending,): (i64,) = sqlx::query_as("SELECT COUNT(*) FROM folder_body_removals")
        .fetch_one(&pool)
        .await
        .unwrap();
    assert_eq!(pending, 0);
    assert_eq!(version(&pool).await, SCHEMA_VERSION);
}

#[tokio::test]
async fn removing_a_hosted_domain_preserves_its_directory_and_mail_after_upgrade() {
    let (_db, pool) = empty_db().await;
    ensure(&pool).await.unwrap();
    sqlx::raw_sql("ALTER TABLE domains DROP COLUMN is_hosted;
        UPDATE schema_version SET version=75;
        INSERT INTO domains(name) VALUES ('sample.test');
        INSERT INTO accounts(address,domain) VALUES ('owner@sample.test','sample.test');
        INSERT INTO aliases(source_address,target_address,domain) VALUES ('team@sample.test','owner@sample.test','sample.test');
        INSERT INTO groups(name,domain) VALUES ('staff','sample.test');
        INSERT INTO email_groups(address,domain,name) VALUES ('list@sample.test','sample.test','team');
        INSERT INTO mailboxes(id,user_address,name,uidvalidity) VALUES (42,'owner@sample.test','INBOX',1);
        INSERT INTO messages(mailbox_id,uid,maildir_id,internal_date,subject) VALUES (42,1,'fixture',1,'keep this mail');")
        .execute(&pool).await.unwrap();
    ensure(&pool).await.unwrap();
    let directory = crate::domain_store::DomainStore::new(Some(pool.clone()), None);
    assert_eq!(directory.domain_names().await.unwrap(), ["sample.test"]);
    assert!(directory.remove_domain("sample.test").await.unwrap());
    assert!(!directory.remove_domain("sample.test").await.unwrap());
    assert!(directory.list_domains().await.unwrap().is_empty());
    assert!(directory.domain_names().await.unwrap().is_empty());
    for query in [
        "SELECT COUNT(*) FROM accounts WHERE address='owner@sample.test'",
        "SELECT COUNT(*) FROM aliases WHERE source_address='team@sample.test'",
        "SELECT COUNT(*) FROM groups WHERE name='staff'",
        "SELECT COUNT(*) FROM email_groups WHERE address='list@sample.test'",
        "SELECT COUNT(*) FROM messages WHERE mailbox_id=42 AND subject='keep this mail'",
    ] {
        let (count,): (i64,) = sqlx::query_as(query).fetch_one(&pool).await.unwrap();
        assert_eq!(count, 1, "{query}");
    }
    // Environment-hosted aliases need an FK parent without advertising a
    // second hosted domain. Removing the env setting must end that routing.
    directory
        .upsert_alias_by_source("@boot.test", "owner@sample.test")
        .await
        .unwrap();
    assert!(directory.domain_names().await.unwrap().is_empty());
    assert!(
        directory
            .list_aliases()
            .await
            .unwrap()
            .iter()
            .any(|a| a.source_address == "@boot.test")
    );
    directory.add_domain("sample.test", 0).await.unwrap();
    directory.add_domain("sample.test", 0).await.unwrap();
    assert_eq!(directory.domain_names().await.unwrap(), ["sample.test"]);
}

#[tokio::test]
async fn version_76_accounts_keep_their_data_and_start_without_an_identity_mapping() {
    let (_db, pool) = empty_db().await;
    sqlx::raw_sql(
        "CREATE TABLE schema_version(version INTEGER NOT NULL);
         INSERT INTO schema_version VALUES (76);
         CREATE TABLE accounts(address TEXT PRIMARY KEY, password_hash TEXT NOT NULL);
         INSERT INTO accounts VALUES ('legacy@example.test','stored');",
    )
    .execute(&pool)
    .await
    .unwrap();
    ensure(&pool).await.unwrap();
    ensure(&pool).await.unwrap();
    let (hash, owner, mailbox): (String, Option<String>, Option<String>) = sqlx::query_as(
        "SELECT password_hash,principal_id,mailbox_resource_id FROM accounts WHERE address=$1",
    )
    .bind("legacy@example.test")
    .fetch_one(&pool)
    .await
    .unwrap();
    assert_eq!((hash.as_str(), owner, mailbox), ("stored", None, None));
}
