//! Per-user sender allow / block list snapshots for the antispam
//! pipeline (v2.4.1 roadmap Phase 3, RFC 20260711 Phase B §3.3).
//!
//! The pipeline's `PipelineInput.recipient_whitelist` /
//! `recipient_blacklist` fields are read via `SMEMBERS` on the shared
//! kevy sidecar for the primary RCPT. The reads are cheap (a set of
//! ~10-100 lowercased addresses per user) and fail open — network
//! errors return empty sets so a temporary kevy blip can't strand
//! inbound mail. Populating the pipeline's fields with empty sets
//! is the pre-Phase-3 baseline behavior, so the failure mode is
//! "no whitelist/blacklist applied to this specific message" —
//! never a bounce or drop.
//!
//! Called from `crates/receiver/src/smtp_session/events/data/antispam.rs`
//! right before `ctx.inbound_pipeline.run(&mut receive_ctx).await`.

use std::collections::HashSet;
use std::sync::Arc;

use mailrs_core_sidestate::families::sender_lists;

use crate::kevy_net::KevyNetClient;

/// Snapshot both lists in one round trip pair. The caller then hands
/// the results to `ReceiveContext.recipient_whitelist` /
/// `.recipient_blacklist`.
///
/// Sync — MUST be called inside `tokio::task::spawn_blocking`. The
/// underlying `KevyNetClient::with_conn` uses a blocking socket.
pub fn load_recipient_lists(
    client: &KevyNetClient,
    user: &str,
) -> (HashSet<String>, HashSet<String>) {
    // the readers the block-sender tests use, so what they assert is what
    // delivery sees
    let wl = client
        .with_conn(|c| sender_lists::whitelist(c, user))
        .unwrap_or_default();
    let bl = client
        .with_conn(|c| sender_lists::blacklist(c, user))
        .unwrap_or_default();
    (wl, bl)
}

/// Async convenience wrapper — spawns the sync helper on the blocking
/// pool so callers on the async side don't have to think about it.
/// Returns empty sets on any failure (including client absent).
pub async fn load_recipient_lists_async(
    client: Option<Arc<KevyNetClient>>,
    user: &str,
) -> (HashSet<String>, HashSet<String>) {
    let Some(client) = client else {
        return (HashSet::new(), HashSet::new());
    };
    let user_owned = user.to_string();
    tokio::task::spawn_blocking(move || load_recipient_lists(&client, &user_owned))
        .await
        .unwrap_or_default()
}

/// How many messages this deployment has ever had from `host`'s
/// registrable domain.
///
/// Half of the brand-impersonation check: a phish claiming to be
/// Amazon arrives from a domain nothing has ever come from, and a
/// newsletter that merely names Amazon arrives from one with a
/// history. See `mailrs_fraud::brand` for the corpus.
///
/// **Zero when the client is absent or the read fails**, which is the
/// unfamiliar answer — so a kevy outage holds a brand-claiming
/// message rather than delivering it. Every other read in this file
/// fails open; this one fails towards the hold, because the two
/// failures are not symmetric: a held message is one click from the
/// reader, a delivered phish is a credential.
pub async fn domain_seen_async(client: Option<Arc<KevyNetClient>>, host: &str) -> u64 {
    let Some(client) = client else { return 0 };
    let host_owned = host.to_string();
    tokio::task::spawn_blocking(move || {
        let key = mailrs_fraud::brand::seen_key(&mailrs_fraud::brand::registrable(&host_owned));
        client
            .with_conn(|c| c.get(key.as_bytes()).map_err(std::io::Error::from))
            .ok()
            .flatten()
            .and_then(|v| String::from_utf8_lossy(&v).trim().parse().ok())
            .unwrap_or(0)
    })
    .await
    .unwrap_or(0)
}

/// Whether `host`'s web root lands on another registrable domain, and
/// what excuses it ([`mailrs_fraud_lua::stored::Site`]): the store's
/// landing when it has one, otherwise a visit now, recorded for the next
/// message and for every judging of stored mail, which only reads it. The
/// excuses are read the way stored judgings read them
/// ([`mailrs_fraud_lua::stored::site_from`]), for `reader`.
///
/// Called only for a message worth the visit whose `From` domain
/// authenticated it, so visits stay rare, and bounded to a few seconds
/// inside the DATA phase. A visit is made only when [`SiteVisits`] admits
/// one for `client_ip`; a refused one records nothing and reads as not
/// elsewhere, as if the site had never been seen. Without a store
/// nothing is visited (the stored judgings could not see the answer):
/// not elsewhere. A visit that gets no answer is recorded as none, which
/// also reads as not elsewhere; a failed write only means the next
/// message visits again.
///
/// [`SiteVisits`]: crate::site_visit::SiteVisits
pub async fn site_async(
    client: Option<Arc<KevyNetClient>>,
    visits: &crate::site_visit::SiteVisits,
    client_ip: std::net::IpAddr,
    host: &str,
    policy: &mailrs_fraud::Policy,
    reader: &str,
    raw: &[u8],
) -> mailrs_fraud_lua::stored::Site {
    use mailrs_core_sidestate::families::site_landing;
    use mailrs_fraud::burner_domain::Landing;
    let Some(client) = client else {
        return Default::default();
    };
    let (reader_conn, wanted) = (client.clone(), host.to_string());
    let cached = tokio::task::spawn_blocking(move || {
        reader_conn
            .with_conn(|c| site_landing::get(c, &wanted))
            .ok()
            .flatten()
    })
    .await
    .ok()
    .flatten();
    let landing = match cached {
        Some(landing) => landing,
        None => {
            let Some(_slot) = visits.admit(client_ip, crate::site_visit::this_minute()) else {
                tracing::info!(event = "site_visit_refused", %host, %client_ip, "visit limit reached; not visited");
                return Default::default();
            };
            let egress = mailrs_egress::Egress::new("mailrs", std::time::Duration::from_secs(4));
            let visited =
                tokio::time::timeout(std::time::Duration::from_secs(6), egress.landing_host(host))
                    .await
                    .ok()
                    .flatten();
            let landing = match visited {
                Some(at) => Landing::At(at),
                None => Landing::Nowhere,
            };
            let (recorded, visited_host, writer) =
                (landing.clone(), host.to_string(), client.clone());
            let _ = tokio::task::spawn_blocking(move || {
                writer.with_conn(|c| site_landing::put(c, &visited_host, &recorded))
            })
            .await;
            landing
        }
    };
    if !landing.elsewhere(host, &policy.mailbox_providers) {
        return Default::default();
    }
    let (host, policy, reader, raw) = (
        host.to_string(),
        policy.clone(),
        reader.to_string(),
        raw.to_vec(),
    );
    tokio::task::spawn_blocking(move || {
        client
            .with_conn(|c| {
                Ok(mailrs_fraud_lua::stored::site_from(
                    c, &host, &landing, &policy, &reader, &raw,
                ))
            })
            .unwrap_or_default()
    })
    .await
    .unwrap_or_default()
}

/// Whether the sender's domain and the link domains are new to this
/// deployment, as of now: this message is not recorded yet (delivery
/// records it). Without a store, nothing is new.
pub async fn novelty_async(
    client: Option<Arc<KevyNetClient>>,
    sender_host: &str,
    link_hosts: Vec<String>,
) -> mailrs_fraud::novelty::Novelty {
    let Some(client) = client else {
        return Default::default();
    };
    let host = sender_host.to_string();
    let now = chrono::Utc::now().timestamp();
    tokio::task::spawn_blocking(move || {
        client
            .with_conn(|c| {
                Ok(mailrs_core_sidestate::families::domain_first::novelty(
                    Some(c),
                    &host,
                    &link_hosts,
                    now,
                ))
            })
            .unwrap_or_default()
    })
    .await
    .unwrap_or_default()
}

/// `user`'s history with the sender of `from`, before this message is
/// counted, and whether the payment accounts in `payment` it carries
/// change the ones that sender gave before. Without a store, nothing is
/// known: all false.
pub async fn relation_async(
    client: Option<Arc<KevyNetClient>>,
    user: &str,
    from: &str,
    reply_to: &str,
    payment: mailrs_fraud::payment::PaymentIds,
) -> mailrs_fraud::relation::Relation {
    let Some(client) = client else {
        return Default::default();
    };
    let (user, from, reply_to) = (
        user.to_ascii_lowercase(),
        from.to_string(),
        reply_to.to_string(),
    );
    let now = chrono::Utc::now().timestamp();
    tokio::task::spawn_blocking(move || {
        client
            .with_conn(|c| {
                let relation = mailrs_fraud_lua::stored::relation::relation(
                    Some(&mut *c),
                    &user,
                    &from,
                    &reply_to,
                    mailrs_fraud_lua::stored::relation::Counted::Before,
                );
                Ok(mailrs_fraud::relation::Relation {
                    account_changed: mailrs_fraud_lua::stored::relation::account_changed(
                        Some(c),
                        &user,
                        &from,
                        &payment,
                        now,
                    ),
                    ..relation
                })
            })
            .unwrap_or_default()
    })
    .await
    .unwrap_or_default()
}

/// How many registrable domains send to this message's off-domain
/// `Reply-To`, counting this one.
///
/// Records first, then reads, so the domain in hand is included —
/// the fourth arrival is the one that convicts, and it should convict
/// itself rather than only its successors.
///
/// Zero without a network kevy, which reads as *not rotating*: the
/// deployment delivers rather than hides, which is the safe direction
/// to be wrong in when the store is unreachable.
pub async fn reply_rotation_async(
    client: Option<Arc<KevyNetClient>>,
    from_host: &str,
    reply_addr: &str,
) -> u32 {
    let Some(client) = client else { return 0 };
    if !mailrs_fraud::reply_rotation::is_off_domain(from_host, reply_addr) {
        return 0;
    }
    let (host, reply) = (from_host.to_string(), reply_addr.to_string());
    tokio::task::spawn_blocking(move || {
        client
            .with_conn(|c| {
                mailrs_core_sidestate::families::reply_rotation::record(c, &host, &reply);
                Ok(mailrs_core_sidestate::families::reply_rotation::domains(
                    c, &host, &reply,
                ))
            })
            .unwrap_or(0)
    })
    .await
    .unwrap_or(0)
}

/// The display names on this deployment's own accounts.
///
/// Published at boot by fastcore, which holds the account store; this
/// process does not, and needs them to see a stranger wearing one of
/// our own people's names. Empty switches that check off, which
/// delivers rather than holds.
pub async fn account_names_async(client: Option<Arc<KevyNetClient>>) -> Vec<String> {
    let Some(client) = client else {
        return Vec::new();
    };
    tokio::task::spawn_blocking(move || {
        client
            .with_conn(|c| Ok(mailrs_core_sidestate::families::account_names::read(c)))
            .unwrap_or_default()
    })
    .await
    .unwrap_or_default()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn empty_key_returns_empty_snapshot() {
        // `mem://` URLs exercise the same command surface without a
        // TCP server — used by the KevyNetClient smoke test too.
        let client = KevyNetClient::new("mem://spam-lists-test-empty");
        let (wl, bl) = load_recipient_lists(&client, "u@example.com");
        assert!(wl.is_empty());
        assert!(bl.is_empty());
    }

    #[test]
    fn populated_key_lowercases_entries() {
        let client = KevyNetClient::new("mem://spam-lists-test-populated");
        // Seed the sets. The whitelist entry is uppercased on the way
        // in so the assertion proves normalization.
        client
            .with_conn(|c| {
                c.sadd(
                    sender_lists::whitelist_key("u@example.com").as_bytes(),
                    &[b"Friend@GOLIA.jp"],
                )
                .map_err(std::io::Error::from)
            })
            .expect("sadd whitelist");
        client
            .with_conn(|c| {
                c.sadd(
                    sender_lists::blacklist_key("u@example.com").as_bytes(),
                    &[b"spammer@EVIL.com"],
                )
                .map_err(std::io::Error::from)
            })
            .expect("sadd blacklist");

        let (wl, bl) = load_recipient_lists(&client, "U@Example.com");
        assert!(wl.contains("friend@golia.jp"));
        assert!(bl.contains("spammer@evil.com"));
        assert_eq!(wl.len(), 1);
        assert_eq!(bl.len(), 1);
    }
}
