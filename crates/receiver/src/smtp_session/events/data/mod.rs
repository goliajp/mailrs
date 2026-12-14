use std::net::SocketAddr;

use futures_util::{SinkExt, StreamExt};
use tokio::io::{AsyncRead, AsyncWrite};
use tokio_util::codec::Framed;

use mailrs_smtp_proto::response::Response;
use mailrs_smtp_proto::session::{Session, State};
use mailrs_smtp_proto::unstuff_data;

use mailrs_smtp_codec::{SmtpCodec, SmtpInput};

use super::super::headers::{format_masked_received_header, format_received_header};
use super::super::{ConnectionContext, DATA_TIMEOUT, SessionAction};
use super::reply::{code, send_reply};

mod antispam;
mod limit_gate;
mod mask_audit;
mod mock_gate;
mod sender_gate;
mod spool_accept;

use antispam::{AntiSpamOutcome, run_antispam};

pub(super) async fn handle_need_data<S>(
    framed: &mut Framed<S, SmtpCodec>,
    session: &mut Session,
    mut reverse_path: String,
    forward_paths: Vec<String>,
    addr: SocketAddr,
    ctx: &ConnectionContext,
    conn_id: u64,
) -> SessionAction
where
    S: AsyncRead + AsyncWrite + Unpin,
{
    let resp = Response::data_start();
    if framed.send(resp.format()).await.is_err() {
        return SessionAction::Close;
    }
    framed.codec_mut().enter_data_mode();

    // the signed-in account, for a submission: outbound mail is counted
    // and paused by it, whichever address the mail is sent from
    let auth_user = match &session.state {
        State::Authenticated { username, .. } => Some(username.clone()),
        State::MailFrom { username, .. } | State::RcptTo { username, .. } => username.clone(),
        _ => None,
    };
    let is_authenticated = auth_user.is_some();

    match tokio::time::timeout(DATA_TIMEOUT, framed.next()).await {
        Ok(Some(Ok(SmtpInput::Data(raw)))) => {
            let body = unstuff_data(&raw);
            let mask = match sender_gate::check(
                &session.state,
                &reverse_path,
                &body,
                addr.ip(),
                ctx,
            )
            .await
            {
                sender_gate::SenderGate::Refuse(resp) => return send_reply(framed, resp).await,
                sender_gate::SenderGate::Pass { mask, envelope } => {
                    if let Some(queue_as) = envelope {
                        reverse_path = queue_as;
                    }
                    mask
                }
            };
            if let (Some(mask), Some(user)) = (&mask, &auth_user) {
                mask_audit::record(ctx, user, mask, addr.ip()).await;
            }
            let first_rcpt = forward_paths.first().map(|s| s.as_str()).unwrap_or("");
            let received = match mask {
                Some(_) => format_masked_received_header(&ctx.hostname, first_rcpt),
                None => format_received_header(
                    session.client_domain(),
                    &ctx.hostname,
                    first_rcpt,
                    &addr,
                ),
            };
            let mut full_message = received.into_bytes();
            // RFC 8601 §5: an `Authentication-Results:` naming this host
            // was written by the sender, whatever path the message takes
            // from here; only the one the receiver adds may say that
            let filed = mailrs_rfc5322::auth_results::without_claiming(&body, Some(&ctx.hostname));
            if filed.len() != body.len() {
                tracing::info!(
                    event = "forged_auth_results",
                    "removed an Authentication-Results claiming to be ours"
                );
            }
            full_message.extend_from_slice(&filed);

            let mut target_folder = "INBOX";
            let mut fraud_verdict: Option<String> = None;
            let sandbox_ns = mock_gate::sandbox_namespace(&session.state);
            let all_mock = match mock_gate::check(&forward_paths, sandbox_ns.is_some(), ctx).await {
                mock_gate::MockGate::Mixed => false,
                mock_gate::MockGate::AllMock => true,
                mock_gate::MockGate::Refuse(resp) => return send_reply(framed, resp).await,
            };
            if let Some(user) = &auth_user
                && let Some(resp) = limit_gate::check(user, &forward_paths, ctx, conn_id).await
            {
                return send_reply(framed, resp).await;
            }
            if !is_authenticated && !all_mock && ctx.antispam_enabled {
                match run_antispam(
                    &session.state,
                    addr,
                    &reverse_path,
                    &forward_paths,
                    full_message,
                    conn_id,
                    ctx,
                )
                .await
                {
                    AntiSpamOutcome::Reject(resp) => return send_reply(framed, resp).await,
                    AntiSpamOutcome::Continue {
                        full_message: new_msg,
                        target_folder: tf,
                        fraud_verdict: v,
                    } => {
                        full_message = new_msg;
                        target_folder = tf;
                        fraud_verdict = v;
                    }
                }
            }

            spool_accept::handle_spool_mode(
                framed,
                &reverse_path,
                &forward_paths,
                auth_user,
                conn_id,
                target_folder,
                fraud_verdict,
                sandbox_ns,
                &full_message,
                ctx,
            )
            .await
        }
        Ok(Some(Ok(SmtpInput::DataRejected))) => {
            let resp = Response::new(
                550,
                Some(code(5, 7, 7)),
                "SMTP smuggling detected, message rejected",
            );
            tracing::warn!(
                event = "smtp_smuggling",
                id = conn_id,
                from = %reverse_path,
                "SMTP smuggling attempt detected"
            );
            send_reply(framed, resp).await
        }
        // the codec's only InvalidData: the payload passed the size limit
        Ok(Some(Err(e))) if e.kind() == std::io::ErrorKind::InvalidData => {
            let _ = framed.send(Response::too_large().format()).await;
            SessionAction::Close
        }
        Err(_) => {
            // data transfer timeout
            let _ = framed
                .send(Response::new(421, None, "Data timeout, closing connection").format())
                .await;
            SessionAction::Close
        }
        _ => SessionAction::Close,
    }
}
