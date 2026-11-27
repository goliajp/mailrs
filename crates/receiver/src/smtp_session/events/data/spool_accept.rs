//! DATA acceptance: right after antispam the DATA handler hands off here.
//! The receiver does NOT resolve recipients / run sieve / deliver / relay —
//! it writes the accepted message to the spool and emits a `SpoolDelivered`
//! wake-up, and a core's drain does the rest. A coarse relay guard stays
//! here so the receiver never spools open-relay mail; fine-grained
//! forward/SRS stays in the core.

use base64::{Engine as _, engine::general_purpose::URL_SAFE_NO_PAD};
use futures_util::SinkExt;
use sha2::{Digest, Sha256};
use tokio::io::{AsyncRead, AsyncWrite};
use tokio_util::codec::Framed;

use mailrs_core::event_bus::SmtpEvent;
use mailrs_core::spool::{SPOOL_SCHEMA_VERSION, SpoolEnvelope, encode_spool_blob};
use mailrs_smtp_codec::SmtpCodec;
use mailrs_smtp_proto::EnhancedCode;
use mailrs_smtp_proto::response::Response;

use super::super::super::{ConnectionContext, SessionAction};

/// Handle a DATA payload: coarse relay guard → encode envelope + body →
/// write spool → emit `SpoolDelivered` → 250. Returns the next session
/// action. `full_message` is the antispam-processed body (Received header
/// already prepended).
#[allow(clippy::too_many_arguments)]
pub(super) async fn handle_spool_mode<S>(
    framed: &mut Framed<S, SmtpCodec>,
    reverse_path: &str,
    forward_paths: &[String],
    auth_user: Option<String>,
    conn_id: u64,
    target_folder: &str,
    fraud_verdict: Option<String>,
    sandbox_ns: Option<String>,
    full_message: &[u8],
    ctx: &ConnectionContext,
) -> SessionAction
where
    S: AsyncRead + AsyncWrite + Unpin,
{
    let is_authenticated = auth_user.is_some();
    // Coarse open-relay guard: an unauthenticated session with any forward-path
    // outside our local domains is a relay attempt — reject the whole
    // transaction (matches the monolith's RelayDenied on enqueue_remote_rcpts).
    if !is_authenticated && has_remote_rcpt(forward_paths, &ctx.runtime.local_domains.current()) {
        let resp = Response::new(
            550,
            Some(EnhancedCode {
                class: 5,
                subject: 7,
                detail: 1,
            }),
            "Relay access denied",
        );
        if framed.send(resp.format()).await.is_err() {
            return SessionAction::Close;
        }
        return SessionAction::Continue;
    }

    let received_at = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_secs())
        .unwrap_or(0);
    let env = SpoolEnvelope {
        reverse_path: reverse_path.to_string(),
        forward_paths: forward_paths.to_vec(),
        is_authenticated,
        auth_user,
        conn_id,
        target_folder: target_folder.to_string(),
        received_at,
        fraud_verdict,
        sandbox_ns,
        schema_version: SPOOL_SCHEMA_VERSION,
    };
    let blob = encode_spool_blob(&env, full_message);

    let resp = match ctx.spool_sink.write(&blob).await {
        Ok(spool_id) => {
            // The Maildir filename includes the receiver host and process ID.
            let digest = Sha256::digest(spool_id.as_bytes());
            let queue_id = URL_SAFE_NO_PAD.encode(&digest[..16]);
            tracing::info!(%queue_id, file = %spool_id, "SMTP message queued");
            ctx.event_bus.emit(SmtpEvent::SpoolDelivered {
                spool_id,
                recipient_count: forward_paths.len(),
            });
            ctx.metrics.on_message_delivered();
            let mut reply = Response::data_ok();
            reply.message.push_str(" as ");
            reply.message.push_str(&queue_id);
            reply
        }
        Err(e) => {
            tracing::error!(
                event = "spool_write_failed",
                error = %e,
                "receiver spool write failed; message NOT accepted"
            );
            Response::new(
                451,
                Some(EnhancedCode {
                    class: 4,
                    subject: 3,
                    detail: 0,
                }),
                "Local error in processing",
            )
        }
    };
    if framed.send(resp.format()).await.is_err() {
        return SessionAction::Close;
    }
    SessionAction::Continue
}

/// True if any forward-path is on a non-local domain, by [`is_local_domain`]
/// (empty `local_domains` means "accept all as local").
fn has_remote_rcpt(forward_paths: &[String], local_domains: &[String]) -> bool {
    use super::super::super::address::is_local_domain;
    forward_paths.iter().any(|r| {
        r.rsplit_once('@')
            .map(|(_, d)| !is_local_domain(d, local_domains))
            .unwrap_or(false)
    })
}

#[cfg(test)]
mod tests {
    use super::has_remote_rcpt;

    #[test]
    fn all_local_is_not_remote() {
        let local = vec!["smk.ai".to_string()];
        assert!(!has_remote_rcpt(
            &["a@smk.ai".into(), "b@smk.ai".into()],
            &local
        ));
    }

    #[test]
    fn any_remote_is_remote() {
        let local = vec!["smk.ai".to_string()];
        assert!(has_remote_rcpt(
            &["a@smk.ai".into(), "b@gmail.com".into()],
            &local
        ));
    }

    #[test]
    fn rcpt_domain_match_is_case_insensitive() {
        // local_domains arrive lowercased from config; a mixed-case RCPT domain
        // still matches because is_local_domain lowercases the RCPT side.
        let local = vec!["smk.ai".to_string()];
        assert!(!has_remote_rcpt(&["a@smk.AI".into()], &local));
    }

    #[test]
    fn empty_local_domains_means_all_local() {
        // matches is_local_domain: no configured local domains -> accept all
        // as local (never relay-deny), consistent with the delivery classifier.
        assert!(!has_remote_rcpt(&["a@anywhere.com".into()], &[]));
    }

    #[test]
    fn no_at_sign_is_not_remote() {
        // a bare token (no domain) can't be classified remote — leave to core
        let local = vec!["smk.ai".to_string()];
        assert!(!has_remote_rcpt(&["postmaster".into()], &local));
    }
}
