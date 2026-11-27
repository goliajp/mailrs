//! Sender configuration, read once at boot from the environment.

use std::sync::Arc;

use mailrs_core_sidestate::families::dkim_signers::DkimSigners;

use super::*;

#[derive(Clone)]
pub(super) struct Cfg {
    pub(super) kevy_url: String,
    /// EHLO name announced on outbound sessions. Must match the PTR of
    /// the sending IP — receivers check forward-confirmed reverse DNS.
    pub(super) helo: String,
    /// Domain used in `MAILER-DAEMON@…` on DSNs we originate. Distinct
    /// from `helo`: this one has to survive DMARC at the far end, so it
    /// must be a domain with an aligned DKIM key, not the MTA hostname.
    /// See `bounce::compose_dsn`.
    pub(super) dsn_from_domain: String,
    pub(super) max_attempts: u32,
    pub(super) poll_ms: u64,
    pub(super) retry_min_secs: i64,
    /// How long a message may stay in the queue before it bounces —
    /// Postfix's `maximal_queue_lifetime`, and the rule RFC 5321
    /// §4.5.4.1 states. `max_attempts` is only a backstop beside it.
    pub(super) max_queue_lifetime_secs: i64,
    /// Per-account hourly ceilings past which outbound mail is held.
    pub(super) pause_limits: Arc<super::pause::PauseLimits>,
    /// Default and per-domain signing identities. Forwarded mail also
    /// uses the default key and selector for ARC.
    pub(super) dkim: Option<Arc<DkimSignConfig>>,
}

fn load_dkim_from_env() -> Result<Option<Arc<DkimSignConfig>>, String> {
    let pem = if let Some(path) = std::env::var_os("MAILRS_DKIM_PRIVATE_KEY")
        .or_else(|| std::env::var_os("MAILRS_DKIM_PRIVATE_KEY_PEM_FILE"))
    {
        std::fs::read_to_string(&path)
            .map_err(|e| format!("cannot read the configured DKIM signing key at {path:?}: {e}"))?
    } else if let Ok(pem) = std::env::var("MAILRS_DKIM_PRIVATE_KEY_PEM") {
        pem
    } else {
        return Ok(None);
    };
    let required = |name| {
        std::env::var(name)
            .ok()
            .filter(|s| !s.trim().is_empty())
            .ok_or_else(|| format!("{name} is required with a DKIM signing key"))
    };
    let domain = required("MAILRS_DKIM_DOMAIN")?;
    let selector = required("MAILRS_DKIM_SELECTOR")?;
    // Per-domain overrides from MAILRS_DKIM_KEYS. Without these every
    // outbound message signs with the default `d=`, which only aligns
    // for the default domain — every other hosted domain fails DMARC
    // the moment SPF stops covering it (i.e. on any forward).
    let extra_keys = mailrs_outbound_queue::dkim_env::extra_keys_from_env();
    if extra_keys.is_empty() {
        tracing::info!("DKIM: single-domain mode (MAILRS_DKIM_KEYS unset)");
    } else {
        let mut domains: Vec<&str> = extra_keys.keys().map(String::as_str).collect();
        domains.sort_unstable();
        tracing::info!(
            count = extra_keys.len(),
            domains = %domains.join(","),
            "DKIM: per-domain signing keys loaded"
        );
    }
    let config = DkimSignConfig {
        selector,
        domain,
        private_key_pem: pem,
        parsed_key: Arc::new(std::sync::OnceLock::new()),
        extra_keys,
    };
    config.rsa_key()?;
    Ok(Some(Arc::new(config)))
}

/// What `dkim` can sign, as the domain check reads it.
fn dkim_signers(dkim: Option<&DkimSignConfig>) -> DkimSigners {
    match dkim {
        Some(d) => DkimSigners {
            default_domain: Some(d.domain.to_ascii_lowercase()),
            selectors: mailrs_outbound_queue::dkim_signers::usable_selectors(d),
        },
        None => DkimSigners::default(),
    }
}

/// Replace the published DKIM signers with what `dkim` can sign.
pub(super) fn publish_dkim_signers(
    conn: &mut kevy_client::Connection,
    dkim: Option<&DkimSignConfig>,
) -> std::io::Result<DkimSigners> {
    let signers = dkim_signers(dkim);
    mailrs_core_sidestate::families::dkim_signers::publish(conn, &signers, now_secs())?;
    Ok(signers)
}

/// Connect once at boot, exiting when that fails so a bad URL surfaces
/// now, and publish which domains this process signs for: webapi's domain
/// check cannot read the key files and asks this instead.
pub(super) fn boot_kevy(cfg: &Cfg) {
    mailrs_core_sidestate::network_store::require_supported(&cfg.kevy_url);
    let mut conn = match kevy(&cfg.kevy_url) {
        Ok(c) => c,
        Err(e) => {
            tracing::error!(err = %e, "kevy connect failed at boot — exiting");
            std::process::exit(2);
        }
    };
    match publish_dkim_signers(&mut conn, cfg.dkim.as_deref()) {
        Ok(s) => tracing::info!(
            domains = s.selectors.len(),
            "DKIM: published signing domains"
        ),
        Err(e) => tracing::warn!(err = %e, "DKIM: publishing signing domains failed"),
    }
}

impl Cfg {
    pub(super) fn from_env() -> Self {
        Self {
            kevy_url: std::env::var("MAILRS_KEVY_URL")
                .expect("MAILRS_KEVY_URL required (kevy://host:port)"),
            helo: std::env::var("MAILRS_HELO_HOSTNAME")
                .unwrap_or_else(|_| "mail.golia.jp".to_string()),
            dsn_from_domain: mailrs_fastcore::bounce::dsn_identity().1,
            pause_limits: Arc::new(pause::PauseLimits::from_env().unwrap_or_else(|e| {
                eprintln!("{e}");
                std::process::exit(2)
            })),
            max_attempts: std::env::var("MAILRS_SENDER_MAX_ATTEMPTS")
                .ok()
                .and_then(|s| s.parse().ok())
                .unwrap_or(retry::DEFAULT_MAX_ATTEMPTS),
            max_queue_lifetime_secs: std::env::var("MAILRS_SENDER_MAX_QUEUE_LIFETIME_SECS")
                .ok()
                .and_then(|s| s.parse().ok())
                .unwrap_or(retry::DEFAULT_MAX_QUEUE_LIFETIME_SECS),
            poll_ms: std::env::var("MAILRS_SENDER_POLL_MS")
                .ok()
                .and_then(|s| s.parse().ok())
                .unwrap_or(500),
            retry_min_secs: std::env::var("MAILRS_SENDER_RETRY_MIN_SECS")
                .ok()
                .and_then(|s| s.parse().ok())
                .unwrap_or(60),
            dkim: load_dkim_from_env().unwrap_or_else(|e| {
                eprintln!("Cannot start outbound delivery: {e}");
                std::process::exit(2)
            }),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use mailrs_core_sidestate::families::dkim_signers::read;

    #[test]
    fn a_sender_without_dkim_publishes_that_it_signs_nothing() {
        let mut c = kevy_client::Connection::connect("mem://sender-dkim-off").unwrap();
        publish_dkim_signers(&mut c, None).unwrap();
        let back = read(&mut c).unwrap().expect("published");
        assert_eq!(back.signers, DkimSigners::default());
    }

    #[test]
    fn a_key_that_does_not_parse_is_not_published_as_a_signer() {
        let mut c = kevy_client::Connection::connect("mem://sender-dkim-broken").unwrap();
        let mut extra = std::collections::HashMap::new();
        extra.insert(
            "golia.ai".to_string(),
            mailrs_outbound_queue::dkim_sign::DkimDomainKey {
                selector: "s2".into(),
                private_key_pem: "not a key".into(),
                ..Default::default()
            },
        );
        let cfg = DkimSignConfig {
            selector: "mail".into(),
            domain: "Golia.JP".into(),
            private_key_pem: "not a key either".into(),
            extra_keys: extra,
            ..Default::default()
        };
        publish_dkim_signers(&mut c, Some(&cfg)).unwrap();
        let back = read(&mut c).unwrap().expect("published");
        assert_eq!(back.signers.default_domain.as_deref(), Some("golia.jp"));
        assert!(back.signers.selectors.is_empty(), "{back:?}");
    }
}
