//! The outbound queue as the admin page sees it, and the retry action.

use axum::{
    Json,
    extract::{Extension, Path},
    http::StatusCode,
};
use mailrs_core_sidestate::families::outbound::{
    INFLIGHT, PENDING_IDX, Promotion, RETRY_IDX, failures, job_key, take_retry,
};

use super::now_secs;
use crate::handlers::kevy_util::with_kevy;
use crate::handlers::management_login::ManagementAdministrator;

/// Up to 100 ids each of queued, waiting between attempts, in flight and
/// failed for good, one row per job, without the message body.
pub(crate) fn queue_rows(
    c: &mut kevy_client::Connection,
) -> std::io::Result<Vec<serde_json::Value>> {
    let mut items = active_queue_rows(c)?;
    items.extend(failed_rows(c)?);
    Ok(items)
}

pub(crate) fn active_queue_rows(
    c: &mut kevy_client::Connection,
) -> std::io::Result<Vec<serde_json::Value>> {
    let lists = [
        ("pending", c.lrange(PENDING_IDX, 0, 99)?),
        ("retrying", c.zrange(RETRY_IDX, 0, 99)?),
        ("inflight", c.lrange(INFLIGHT, 0, 99)?),
    ];
    let mut seen = std::collections::HashSet::new();
    let mut items = Vec::new();
    for (label, ids) in lists {
        for id in ids {
            let id = String::from_utf8_lossy(&id).into_owned();
            if !seen.insert(id.clone()) {
                continue;
            }
            let Some(blob) = c.hget(job_key(&id).as_bytes(), b"blob")? else {
                continue;
            };
            let Ok(number) = id.parse::<i64>() else {
                continue;
            };
            let Ok(serde_json::Value::Object(mut row)) = serde_json::from_slice(&blob) else {
                continue;
            };
            // Only scalar metadata belongs in the administrative view. New
            // storage fields stay private until explicitly added here.
            row.retain(|field, value| match field.as_str() {
                "sender" | "recipient" | "kind" | "account" => value.is_string(),
                "original_sender" | "last_error" | "send_id" => {
                    value.is_string() || value.is_null()
                }
                "attempts" | "created_at" | "updated_at" | "last_attempt_at" => value.is_i64(),
                "next_retry" | "scheduled_at" => value.is_i64() || value.is_null(),
                _ => false,
            });
            row.insert("id".into(), number.into());
            row.insert("status".into(), label.into());
            items.push(serde_json::Value::Object(row));
        }
    }
    Ok(items)
}

/// The 100 newest jobs that failed for good. The job is usually gone, so
/// the row is the failure record; a job still kept fills in the sender
/// and recipient an old record lacks.
fn failed_rows(c: &mut kevy_client::Connection) -> std::io::Result<Vec<serde_json::Value>> {
    let mut rows = Vec::new();
    for f in failures(c)?.into_iter().take(100) {
        let Ok(id) = f.id.parse::<i64>() else {
            continue;
        };
        let (mut sender, mut recipient) = (f.sender, f.recipient);
        if (sender.is_empty() || recipient.is_empty())
            && let Some(blob) = c.hget(job_key(&f.id).as_bytes(), b"blob")?
            && let Ok(job) = serde_json::from_slice::<serde_json::Value>(&blob)
        {
            let field = |k: &str| {
                job.get(k)
                    .and_then(|v| v.as_str())
                    .unwrap_or("")
                    .to_string()
            };
            if sender.is_empty() {
                sender = field("sender");
            }
            if recipient.is_empty() {
                recipient = field("recipient");
            }
        }
        rows.push(serde_json::json!({
            "id": id,
            "status": "failed",
            "sender": sender,
            "recipient": recipient,
            "last_error": f.reason,
            "failed_at": f.failed_at,
        }));
    }
    Ok(rows)
}

/// Installation-wide counters. A storage error makes the snapshot unavailable.
pub async fn get_queue_stats() -> Result<Json<serde_json::Value>, StatusCode> {
    with_kevy(|c| {
        Ok(serde_json::json!({
            "pending": c.llen(PENDING_IDX)? + c.zcard(RETRY_IDX)?,
            "inflight": c.llen(INFLIGHT)?,
            "suppression": c.scard(mailrs_core_sidestate::families::outbound::SUPPRESSION)?,
        }))
    })
    .map(Json)
}

pub async fn list_admin_queue() -> Result<Json<serde_json::Value>, StatusCode> {
    let items = with_kevy(queue_rows)?;
    Ok(Json(serde_json::json!({ "items": items })))
}

#[derive(Debug, PartialEq, Eq)]
pub(crate) enum RetryOutcome {
    Released,
    NotFound,
    /// The job exists but is not waiting between attempts: it is queued,
    /// in flight, or finished.
    NotWaiting,
}

/// Release a job waiting on `retry-idx` onto `pending-idx` now.
pub(crate) fn retry_now(
    c: &mut kevy_client::Connection,
    id: i64,
    now: i64,
) -> std::io::Result<RetryOutcome> {
    let id_str = id.to_string();
    let key = job_key(&id_str);
    let key = key.as_bytes();
    let Some(score) = c.zscore(RETRY_IDX, id_str.as_bytes())? else {
        return if c.exists(&[key])? == 0 {
            Ok(RetryOutcome::NotFound)
        } else {
            Ok(RetryOutcome::NotWaiting)
        };
    };
    let original = c
        .hget(key, b"blob")?
        .ok_or_else(|| std::io::Error::other("waiting job has no envelope"))?;
    let mut envelope: serde_json::Map<String, serde_json::Value> =
        serde_json::from_slice(&original).map_err(std::io::Error::other)?;
    envelope.remove("last_attempt_at");
    let updated = serde_json::to_vec(&envelope).map_err(std::io::Error::other)?;
    // The sender and every manual release claim the same sorted-set member.
    // If storage fails after removal, the stale-job sweep finds the unindexed
    // pending job. Do not write an envelope over a concurrent delivery.
    if take_retry(c, id_str.as_bytes(), score)? != Promotion::Taken {
        return Ok(RetryOutcome::NotWaiting);
    }
    const RELEASE: &[u8] = br#"
if redis.call('HGET', KEYS[1], 'state') ~= 'pending'
    or redis.call('HGET', KEYS[1], 'blob') ~= ARGV[1] then return 0 end
redis.call('HSET', KEYS[1], 'blob', ARGV[2], 'updated_at', ARGV[3])
return 1"#;
    let reply = c.pipeline(|p| {
        p.cmd(&[
            b"EVAL",
            RELEASE,
            b"1",
            key,
            &original,
            &updated,
            now.to_string().as_bytes(),
        ]);
    })?;
    match reply.as_slice() {
        [kevy_client::Reply::Int(1)] => {}
        [kevy_client::Reply::Int(0)] => return Ok(RetryOutcome::NotWaiting),
        _ => return Err(std::io::Error::other("could not release waiting job")),
    }
    c.lpush(PENDING_IDX, &[id_str.as_bytes()])?;
    Ok(RetryOutcome::Released)
}

/// POST /api/queue/{id}/retry — send a job that is waiting for its next
/// attempt now using a recently authenticated installation administrator.
pub async fn queue_retry(
    Extension(operator): Extension<ManagementAdministrator>,
    Path(id): Path<i64>,
) -> Result<StatusCode, StatusCode> {
    crate::handlers::audit::record_required(
        &operator.id,
        "outbound.retry.requested",
        &id.to_string(),
        "release retry backoff",
    )?;
    let now = now_secs();
    match with_kevy(move |c| retry_now(c, id, now))? {
        RetryOutcome::Released => Ok(StatusCode::NO_CONTENT),
        RetryOutcome::NotFound => Err(StatusCode::NOT_FOUND),
        RetryOutcome::NotWaiting => Err(StatusCode::CONFLICT),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn conn(name: &str) -> kevy_client::Connection {
        kevy_client::Connection::connect(&format!("mem://{name}")).unwrap()
    }

    fn put_job(c: &mut kevy_client::Connection, id: &str, blob: &str) {
        c.hset(
            job_key(id).as_bytes(),
            &[(b"blob" as &[u8], blob.as_bytes()), (b"state", b"pending")],
        )
        .unwrap();
    }

    #[test]
    fn the_list_labels_each_state_once_and_drops_the_body() {
        let mut c = conn("queue-rows");
        put_job(
            &mut c,
            "1",
            r#"{"id":1,"recipient":"a@b.c","message_data_b64":"QUJD"}"#,
        );
        put_job(
            &mut c,
            "2",
            r#"{"id":2,"recipient":"d@e.f","message_data_b64":"QUJD"}"#,
        );
        c.lpush(PENDING_IDX, &[b"1", b"1"]).unwrap();
        c.zadd(RETRY_IDX, &[(5.0, b"2" as &[u8])]).unwrap();
        let rows = queue_rows(&mut c).unwrap();
        assert_eq!(rows.len(), 2);
        assert_eq!(
            (rows[0]["id"].as_i64(), rows[0]["status"].as_str()),
            (Some(1), Some("pending"))
        );
        assert_eq!(
            (rows[1]["id"].as_i64(), rows[1]["status"].as_str()),
            (Some(2), Some("retrying"))
        );
        assert!(rows.iter().all(|r| r.get("message_data_b64").is_none()));
    }

    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    async fn retry_releases_only_a_waiting_job_and_says_when_there_is_none() {
        let (_server, url) = mailrs_test_docker::kevy::kevy_server().await;
        let mut c = kevy_client::Connection::connect(&url).unwrap();
        assert_eq!(retry_now(&mut c, 9, 100).unwrap(), RetryOutcome::NotFound);

        put_job(&mut c, "3", r#"{"id":3,"attempts":2,"last_attempt_at":90}"#);
        c.lpush(PENDING_IDX, &[b"3"]).unwrap();
        assert_eq!(retry_now(&mut c, 3, 100).unwrap(), RetryOutcome::NotWaiting);

        put_job(&mut c, "4", r#"{"id":4,"attempts":2,"last_attempt_at":90}"#);
        c.zadd(RETRY_IDX, &[(500.0, b"4" as &[u8])]).unwrap();
        let mut second = kevy_client::Connection::connect(&url).unwrap();
        let barrier = std::sync::Barrier::new(2);
        let outcomes = std::thread::scope(|scope| {
            let other = scope.spawn(|| {
                barrier.wait();
                retry_now(&mut second, 4, 100).unwrap()
            });
            barrier.wait();
            [retry_now(&mut c, 4, 100).unwrap(), other.join().unwrap()]
        });
        assert!(outcomes.contains(&RetryOutcome::Released));
        assert!(outcomes.contains(&RetryOutcome::NotWaiting));
        assert_eq!(
            c.lrange(PENDING_IDX, 0, -1).unwrap(),
            [b"4".to_vec(), b"3".to_vec()]
        );
        assert!(c.zscore(RETRY_IDX, b"4").unwrap().is_none());
        assert_eq!(c.lrange(PENDING_IDX, 0, 0).unwrap(), vec![b"4".to_vec()]);
        let blob = c.hget(job_key("4").as_bytes(), b"blob").unwrap().unwrap();
        let env: serde_json::Value = serde_json::from_slice(&blob).unwrap();
        assert!(env.get("last_attempt_at").is_none());
        assert_eq!(env["attempts"], 2);
    }

    #[test]
    fn failed_jobs_are_listed_with_who_sent_them_to_whom() {
        use mailrs_core_sidestate::families::outbound::{
            FAILED_SET, Failure, failed_audit_key, record_failure,
        };
        let mut c = conn("queue-failed");
        record_failure(
            &mut c,
            &Failure {
                id: "7".into(),
                failed_at: 300,
                reason: "550 no such user".into(),
                sender: "a@x.test".into(),
                recipient: "b@y.test".into(),
            },
        )
        .unwrap();
        // an old record without sender and recipient, its job still kept
        c.sadd(FAILED_SET, &[b"5"]).unwrap();
        c.hset(
            failed_audit_key("5").as_bytes(),
            &[
                (b"failed_at" as &[u8], b"100"),
                (b"reason", b"malformed envelope"),
            ],
        )
        .unwrap();
        put_job(
            &mut c,
            "5",
            r#"{"id":5,"sender":"c@x.test","recipient":"d@z.test"}"#,
        );

        let rows = queue_rows(&mut c).unwrap();
        let failed: Vec<_> = rows.iter().filter(|r| r["status"] == "failed").collect();
        assert_eq!(failed.len(), 2);
        assert_eq!(failed[0]["id"], 7, "newest first");
        assert_eq!(failed[0]["recipient"], "b@y.test");
        assert_eq!(failed[0]["last_error"], "550 no such user");
        assert_eq!(failed[0]["failed_at"], 300);
        assert_eq!(
            failed[1]["sender"], "c@x.test",
            "filled in from the kept job"
        );
        assert_eq!(failed[1]["recipient"], "d@z.test");
    }
}
