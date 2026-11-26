//! The outbound queue state machine: claim, recover, promote, requeue.
//!
//! `pop_next` uses BRPOP with a bounded wait and an atomic check on the
//! row's state, so a crash between the pop and the claim leaves the item
//! recoverable rather than lost.

use std::time::Duration;

use super::config::*;
use super::*;
use mailrs_core_sidestate::families::outbound as ob;

/// Wait for a ready job, then claim it if its row is still pending.
pub(super) async fn pop_next(cfg: Cfg, wait: Duration) -> std::io::Result<Option<String>> {
    spawn_blocking(move || {
        let mut c = kevy(&cfg.kevy_url)?;
        let Some((_key, id_bytes)) = c.brpop(&[PENDING_IDX_KEY], Some(wait))? else {
            super::ops::popped(false);
            return Ok(None);
        };
        super::ops::popped(true);
        let id = String::from_utf8_lossy(&id_bytes).to_string();
        // The id has left the list whatever the claim says. A job that is
        // still pending afterwards sits in no index, and `recover` puts it
        // back once it is old enough not to be mid-claim.
        let mut claim = try_claim(&mut c, &id)?;
        // An older producer can wake BRPOP before its job hash is visible.
        // Keep the claim conditional so this also handles duplicate IDs.
        for delay_ms in [5, 20, 75] {
            if claim != Claim::Missing {
                break;
            }
            std::thread::sleep(Duration::from_millis(delay_ms));
            claim = try_claim(&mut c, &id)?;
        }
        match claim {
            Claim::Won => Ok(Some(id)),
            Claim::Missing => {
                tracing::info!(%id, "claim skipped: no job row");
                Ok(None)
            }
            Claim::NotPending(state) => {
                tracing::debug!(%id, %state, "claim skipped: job is not pending");
                Ok(None)
            }
        }
    })
    .await
    .map_err(|e| std::io::Error::other(format!("join: {e}")))?
}

#[derive(Debug, PartialEq, Eq)]
pub(super) enum Claim {
    Won,
    /// No job row: a duplicate id whose job finished and expired, or a
    /// row that is not visible yet.
    Missing,
    /// Inflight or finished: a duplicate id.
    NotPending(String),
}

pub(super) fn try_claim(c: &mut kevy_client::Connection, id: &str) -> std::io::Result<Claim> {
    // Keep the state check and both writes on the job's owning shard. BRPOP
    // has consumed the index entry, so aborting a claim can strand ready mail.
    const CLAIM: &[u8] = br#"
local state = redis.call('HGET', KEYS[1], 'state')
if not state then return 0 end
if state ~= 'pending' then return state end
redis.call('HINCRBY', KEYS[1], 'attempts', 1)
redis.call('HSET', KEYS[1], 'state', 'inflight', 'claimed_at', ARGV[1])
return 1
"#;
    let key = ob::job_key(id);
    let now = now_secs_str();
    let replies = c.pipeline(|p| {
        p.cmd(&[b"EVAL", CLAIM, b"1", key.as_bytes(), now.as_bytes()]);
    })?;
    use kevy_client::Reply;
    match replies.as_slice() {
        [Reply::Int(1)] => Ok(Claim::Won),
        [Reply::Int(0)] => Ok(Claim::Missing),
        [Reply::Bulk(state)] => Ok(Claim::NotPending(
            String::from_utf8_lossy(state).into_owned(),
        )),
        other => Err(std::io::Error::other(format!("claim job {id}: {other:?}"))),
    }
}

/// Fetch the envelope for `id`. Returns `Ok(None)` if blob missing.
///
/// v2.5.3 §P8-B-C: reads the v2 job hash's `blob` field (enqueue's
/// dual-write mirrors the same JSON there since Phase 6.2). Legacy
/// `mailrs:outbound:{id}` hash is no longer touched by sender.
pub(super) async fn load_envelope(
    cfg: Cfg,
    id: String,
) -> std::io::Result<Option<serde_json::Value>> {
    spawn_blocking(move || {
        let mut c = kevy(&cfg.kevy_url)?;
        let blob = c.hget(ob::job_key(&id).as_bytes(), b"blob")?;
        let Some(bytes) = blob else { return Ok(None) };
        let v: serde_json::Value = serde_json::from_slice(&bytes)
            .map_err(|e| std::io::Error::other(format!("blob json: {e}")))?;
        Ok(Some(v))
    })
    .await
    .map_err(|e| std::io::Error::other(format!("join: {e}")))?
}

/// Delete the blob for `id` (successful delivery or terminal failure).
///
/// v2.5.1 §P8-B-A dual-write completion (roadmap addendum discovered
/// via crash-test harness 2026-07-12): sender-side terminal
/// transitions must mirror on the v2 job hash so Phase 7 read
/// cutover (which reads state from `mailrs:outbound:job:{id}`) sees
/// a consistent view. `dual_write_terminal` sets state=delivered and
/// EXPIREs the job hash to 24 h.
pub(super) async fn drop_blob(cfg: Cfg, id: String) -> std::io::Result<()> {
    let id_c = id.clone();
    spawn_blocking(move || {
        let mut c = kevy(&cfg.kevy_url)?;
        // v2.5.3 §P8-B-C: legacy `mailrs:outbound:{id}` DEL removed.
        // Enqueue still writes the legacy hash (Phase 8.2 will drop
        // that too), but sender no longer reads or deletes it.
        dual_write_terminal(&mut c, &id_c, b"delivered")?;
        Ok(())
    })
    .await
    .map_err(|e| std::io::Error::other(format!("join: {e}")))?
}

pub(super) fn now_secs_str() -> String {
    now_secs().to_string()
}

/// v2.5.1 §P8-B-A helper: sender-side terminal transition on the v2
/// job hash. `state` = b"delivered" | b"failed" | b"bounced". Fires
/// after the legacy key has been mutated so any partial-write crash
/// leaves the new hash provably behind the old one — Phase 8 legacy
/// drop won't run until this always fires in lock-step (Phase 7
/// harness gate).
pub(super) fn dual_write_terminal(
    c: &mut kevy_client::Connection,
    id: &str,
    state: &[u8],
) -> std::io::Result<()> {
    let job_k = ob::job_key(id);
    let now = now_secs_str();
    let _ = c.pipeline(|p| {
        p.cmd(&[
            b"HSET",
            job_k.as_bytes(),
            b"state",
            state,
            b"updated_at",
            now.as_bytes(),
        ]);
        p.cmd(&[b"HDEL", job_k.as_bytes(), b"claimed_at"]);
        p.cmd(&[b"EXPIRE", job_k.as_bytes(), b"86400"]);
    });
    Ok(())
}

/// v2.5.1 §P8-B-A helper: sender-side retry (state=pending).
pub(super) fn dual_write_pending(c: &mut kevy_client::Connection, id: &str) -> std::io::Result<()> {
    let job_k = ob::job_key(id);
    let now = now_secs_str();
    c.hset(
        job_k.as_bytes(),
        &[(b"state", b"pending"), (b"updated_at", now.as_bytes())],
    )?;
    c.hdel(job_k.as_bytes(), &[b"claimed_at"])?;
    c.lpush(PENDING_IDX, &[id.as_bytes()])?;
    Ok(())
}

/// Record the job as failed for good — with who sent it to whom, since
/// the job itself is dropped and the admin queue page has nothing else to
/// show — and settle its state.
pub(super) async fn move_to_failed(
    cfg: Cfg,
    id: String,
    reason: String,
    sender: String,
    recipient: String,
) -> std::io::Result<()> {
    spawn_blocking(move || {
        let mut c = kevy(&cfg.kevy_url)?;
        ob::record_failure(
            &mut c,
            &ob::Failure {
                id: id.clone(),
                failed_at: now_secs(),
                reason,
                sender,
                recipient,
            },
        )?;
        dual_write_terminal(&mut c, &id, b"failed")?;
        Ok(())
    })
    .await
    .map_err(|e| std::io::Error::other(format!("join: {e}")))?
}

/// Persist updated envelope (new attempts / last_error) and RPUSH back
/// to the pending tail for a retry.
///
/// v2.5.1 §P8-B-A dual-write completion: on retry, the v2 job hash
/// state resets to pending and the pending-idx list gets a matching
/// LPUSH so Phase 7 read cutover sees the same retry semantics.
pub(super) async fn requeue(
    cfg: Cfg,
    id: String,
    envelope: serde_json::Value,
) -> std::io::Result<()> {
    let id_c = id.clone();
    spawn_blocking(move || {
        let mut c = kevy(&cfg.kevy_url)?;
        // v2.5.3 §P8-B-C: envelope blob now written to the v2 job hash,
        // not the legacy `mailrs:outbound:{id}` hash. `dual_write_pending`
        // handles state=pending + HDEL claimed_at + LPUSH pending-idx.
        let job_k = ob::job_key(&id_c);
        let payload = envelope.to_string();
        c.hset(job_k.as_bytes(), &[(b"blob" as &[u8], payload.as_bytes())])?;
        dual_write_pending(&mut c, &id_c)?;
        Ok(())
    })
    .await
    .map_err(|e| std::io::Error::other(format!("join: {e}")))?
}

#[cfg(test)]
mod tests {
    use super::*;

    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    async fn two_senders_claim_the_same_ready_job_only_once() {
        let (_container, url) = mailrs_test_docker::kevy::kevy_server().await;
        let mut first = kevy(&url).unwrap();
        let mut second = kevy(&url).unwrap();
        for id in 1..=16 {
            let id = id.to_string();
            let key = ob::job_key(&id);
            first
                .hset(key.as_bytes(), &[(b"state", b"pending")])
                .unwrap();
            let barrier = std::sync::Barrier::new(2);
            let claims = std::thread::scope(|scope| {
                let contender = scope.spawn(|| {
                    barrier.wait();
                    try_claim(&mut second, &id).unwrap()
                });
                barrier.wait();
                [
                    try_claim(&mut first, &id).unwrap(),
                    contender.join().unwrap(),
                ]
            });
            assert!(claims.contains(&Claim::Won));
            assert!(
                claims.contains(&Claim::NotPending("inflight".into())),
                "{claims:?}"
            );
            assert_eq!(
                first.hget(key.as_bytes(), b"attempts").unwrap(),
                Some(b"1".to_vec())
            );
        }
    }
}
