//! Jobs that are not due yet: future-dated sends on `scheduled-idx`, and
//! jobs waiting between attempts on `retry-idx`. Both are zsets scored by
//! the time the job becomes due, released onto `pending-idx` by one sweep.

use mailrs_core_sidestate::families::outbound::{Promotion, RETRY_IDX, job_key, take_due};

use super::config::*;
use super::*;

/// Move every due member of both zsets onto `pending-idx`.
pub(super) async fn promote_due(cfg: Cfg) -> std::io::Result<()> {
    spawn_blocking(move || promote_due_on(&mut kevy(&cfg.kevy_url)?, now_secs()))
        .await
        .map_err(|e| std::io::Error::other(format!("join: {e}")))?
}

fn promote_due_on(c: &mut kevy_client::Connection, now: i64) -> std::io::Result<()> {
    for key in [SCHEDULED_KEY, RETRY_IDX] {
        // ascending by score; batch of 100 due items per tick is plenty
        for m in c.zrange(key, 0, 99)? {
            // Check the current score and take the member on its own shard.
            // A manual release may have removed it, or a later delivery
            // attempt may already have parked the same id at a new time.
            match take_due(c, key, &m, now)? {
                Promotion::Taken => {
                    c.lpush(PENDING_IDX_KEY, &[m.as_slice()])?;
                }
                Promotion::Changed => break,
                Promotion::Missing => continue,
            }
        }
    }
    Ok(())
}

/// Park job `id` with its updated envelope until `due_at` (unix seconds).
///
/// The job stays `pending` so a stray copy of its id still on
/// `pending-idx` is claimable; that copy reaches the retry floor and is
/// parked again, which consumes it instead of putting it back.
pub(super) async fn schedule_retry(
    cfg: Cfg,
    id: String,
    envelope: serde_json::Value,
    due_at: i64,
) -> std::io::Result<()> {
    spawn_blocking(move || schedule_retry_on(&mut kevy(&cfg.kevy_url)?, &id, &envelope, due_at))
        .await
        .map_err(|e| std::io::Error::other(format!("join: {e}")))?
}

fn schedule_retry_on(
    c: &mut kevy_client::Connection,
    id: &str,
    envelope: &serde_json::Value,
    due_at: i64,
) -> std::io::Result<()> {
    let job_k = job_key(id);
    let payload = envelope.to_string();
    let now = now_secs_str();
    c.hset(
        job_k.as_bytes(),
        &[
            (b"blob" as &[u8], payload.as_bytes()),
            (b"state", b"pending"),
            (b"updated_at", now.as_bytes()),
        ],
    )?;
    c.hdel(job_k.as_bytes(), &[b"claimed_at"])?;
    c.zadd(RETRY_IDX, &[(due_at as f64, id.as_bytes())])?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The failure this replaces: every early pick-up pushed the id back
    /// onto `pending-idx`, and the list grew to 59,211 entries for 18
    /// jobs. Parking the same job again and again must leave one entry.
    #[test]
    fn parking_a_job_repeatedly_keeps_one_entry_and_leaves_the_queue_alone() {
        let mut c = kevy("mem://retry-queue-park").unwrap();
        for _ in 0..5 {
            let env = serde_json::json!({"id": "7", "attempts": 3});
            schedule_retry_on(&mut c, "7", &env, now_secs() + 600).unwrap();
        }
        assert_eq!(c.zrange(RETRY_IDX, 0, -1).unwrap(), vec![b"7".to_vec()]);
        assert_eq!(c.llen(PENDING_IDX_KEY).unwrap(), 0);
        assert_eq!(
            c.hget(job_key(7).as_bytes(), b"state").unwrap().as_deref(),
            Some(&b"pending"[..])
        );
    }

    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    async fn only_a_due_retry_is_released_onto_the_queue() {
        let (_server, url) = mailrs_test_docker::kevy::kevy_server().await;
        let mut c = kevy(&url).unwrap();
        let env = serde_json::json!({});
        let now = now_secs();
        schedule_retry_on(&mut c, "1", &env, now - 5).unwrap();
        schedule_retry_on(&mut c, "2", &env, now + 600).unwrap();
        // A stale observation of an earlier attempt cannot remove the newer one.
        assert_eq!(
            mailrs_core_sidestate::families::outbound::take_retry(&mut c, b"2", (now - 5) as f64)
                .unwrap(),
            Promotion::Changed
        );
        let mut other = kevy(&url).unwrap();
        let barrier = std::sync::Barrier::new(2);
        std::thread::scope(|scope| {
            let sweep = scope.spawn(|| {
                barrier.wait();
                promote_due_on(&mut other, now).unwrap();
            });
            barrier.wait();
            promote_due_on(&mut c, now).unwrap();
            sweep.join().unwrap();
        });
        assert_eq!(
            c.lrange(PENDING_IDX_KEY, 0, -1).unwrap(),
            vec![b"1".to_vec()]
        );
        assert_eq!(c.zrange(RETRY_IDX, 0, -1).unwrap(), vec![b"2".to_vec()]);

        // A failed publication leaves the stored job available to the periodic sweep.
        c.del(&[PENDING_IDX_KEY]).unwrap();
        c.set(PENDING_IDX_KEY, b"unavailable").unwrap();
        schedule_retry_on(&mut c, "3", &env, now - 1).unwrap();
        assert!(promote_due_on(&mut c, now).is_err());
        c.del(&[PENDING_IDX_KEY]).unwrap();
        recover_on(&mut c, now + 600).unwrap();
        let ready = c.lrange(PENDING_IDX_KEY, 0, -1).unwrap();
        assert_eq!(ready.iter().filter(|id| id.as_slice() == b"3").count(), 1);
        assert!(!ready.iter().any(|id| id.as_slice() == b"2"));
    }
}
