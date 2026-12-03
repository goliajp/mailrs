use std::net::SocketAddr;

use futures_util::{SinkExt, StreamExt};
use tokio::io::{AsyncRead, AsyncWrite};
use tokio_util::codec::Framed;

use mailrs_smtp_proto::response::Response;
use mailrs_smtp_proto::session::{AuthStep, Event, Session};

use mailrs_auth_guard::events::{Channel, Credential, LoginEvent, Outcome};
use mailrs_auth_guard::login::{ProtocolCheck, Verdict};
use mailrs_core::event_bus::SmtpEvent;
use mailrs_smtp_codec::{SmtpCodec, SmtpInput};

use super::credentials::verify_credentials;
use super::{CONNECTION_TIMEOUT, ConnectionContext, SessionAction};

pub(super) async fn handle_need_auth<S>(
    framed: &mut Framed<S, SmtpCodec>,
    session: &mut Session,
    username: String,
    password: String,
    addr: SocketAddr,
    ctx: &ConnectionContext,
    conn_id: u64,
) -> SessionAction
where
    S: AsyncRead + AsyncWrite + Unpin,
{
    sign_in(framed, session, username, password, addr, ctx, conn_id).await
}

pub(super) async fn handle_auth_challenge<S>(
    framed: &mut Framed<S, SmtpCodec>,
    session: &mut Session,
    response: Response,
    step: AuthStep,
    addr: SocketAddr,
    ctx: &ConnectionContext,
    conn_id: u64,
) -> SessionAction
where
    S: AsyncRead + AsyncWrite + Unpin,
{
    if framed.send(response.format()).await.is_err() {
        return SessionAction::Close;
    }
    handle_auth_continuation(framed, session, step, addr, ctx, conn_id).await
}

pub(super) async fn handle_auth_continuation<S>(
    framed: &mut Framed<S, SmtpCodec>,
    session: &mut Session,
    step: AuthStep,
    addr: SocketAddr,
    ctx: &ConnectionContext,
    conn_id: u64,
) -> SessionAction
where
    S: AsyncRead + AsyncWrite + Unpin,
{
    let result = match tokio::time::timeout(CONNECTION_TIMEOUT, framed.next()).await {
        Ok(Some(result)) => result,
        Ok(None) => return SessionAction::Close,
        Err(_) => {
            let _ = framed
                .send(Response::new(421, None, "Idle timeout, closing connection").format())
                .await;
            return SessionAction::Close;
        }
    };
    let input = match result {
        Ok(input) => input,
        Err(_) => return SessionAction::Close,
    };

    match input {
        SmtpInput::Command(line) => {
            let event = session.handle_auth_response(&line, &step);
            match event {
                Event::NeedAuth { username, password } => {
                    sign_in(framed, session, username, password, addr, ctx, conn_id).await
                }
                Event::AuthChallenge {
                    response,
                    step: next_step,
                } => {
                    if framed.send(response.format()).await.is_err() {
                        return SessionAction::Close;
                    }
                    Box::pin(handle_auth_continuation(
                        framed, session, next_step, addr, ctx, conn_id,
                    ))
                    .await
                }
                Event::Reply(resp) => {
                    if framed.send(resp.format()).await.is_err() {
                        return SessionAction::Close;
                    }
                    SessionAction::Continue
                }
                _ => SessionAction::Close,
            }
        }
        _ => SessionAction::Close,
    }
}

/// Verify the credentials unless the login guard has locked this source
/// or account; a locked attempt never reaches the password check.
async fn sign_in<S>(
    framed: &mut Framed<S, SmtpCodec>,
    session: &mut Session,
    username: String,
    password: String,
    addr: SocketAddr,
    ctx: &ConnectionContext,
    conn_id: u64,
) -> SessionAction
where
    S: AsyncRead + AsyncWrite + Unpin,
{
    let source = addr.ip().to_canonical();
    let event = |result| {
        LoginEvent::new(
            Channel::Smtp,
            Credential::Password,
            source,
            &username,
            result,
        )
    };
    let (verdict, account_lock) = ctx.auth_guard.password_gate(source, &username).await;
    let app = match verdict {
        Verdict::Locked { .. } => ProtocolCheck::TryAccountPassword,
        Verdict::Unavailable => ProtocolCheck::Unavailable,
        Verdict::Allowed => ctx.auth_guard.protocol_password(&username, &password).await,
    };
    let verdict = if account_lock > 0 {
        Verdict::Locked {
            retry_after_secs: account_lock,
        }
    } else {
        verdict
    };
    let app = match app {
        ProtocolCheck::AppPassword(_, ref owner) => {
            let permitted = match &ctx.credential_store {
                Some(store) => store.permits_device(&username, owner.clone()).await,
                None if owner.is_none() => {
                    super::credentials::permits_identity(ctx, &username, true).await
                }
                None => Ok(false),
            };
            match permitted {
                Ok(true) => app,
                Ok(false) => ProtocolCheck::AppOnly,
                Err(_) => ProtocolCheck::Unavailable,
            }
        }
        other => other,
    };
    let resp = if let ProtocolCheck::AppPassword(id, owner) = app {
        ctx.auth_guard.app_succeeded(source, &username).await;
        let mut e = event(Outcome::Ok);
        e.credential = Credential::AppPassword;
        e.key_id = Some(id.clone());
        ctx.auth_guard.record(e).await;
        session.set_authenticated(username.clone());
        session.device_credential = Some((id, owner));
        ctx.event_bus.emit(SmtpEvent::Authenticated {
            id: conn_id,
            username,
        });
        Response::auth_ok()
    } else if app == ProtocolCheck::Unavailable {
        Response::new(
            454,
            Some(mailrs_smtp_proto::EnhancedCode {
                class: 4,
                subject: 7,
                detail: 0,
            }),
            "Sign-in temporarily unavailable",
        )
    } else if app == ProtocolCheck::AppOnly {
        ctx.auth_guard.failed(source, &username).await;
        let mut e = event(Outcome::BadPassword);
        e.credential = Credential::AppPassword;
        ctx.auth_guard.record(e).await;
        Response::new(
            535,
            Some(mailrs_smtp_proto::EnhancedCode {
                class: 5,
                subject: 7,
                detail: 8,
            }),
            mailrs_auth_guard::password::app_only_notice(),
        )
    } else if let Verdict::Locked { .. } = verdict {
        ctx.auth_guard.record(event(Outcome::Locked)).await;
        Response::new(
            421,
            Some(mailrs_smtp_proto::EnhancedCode {
                class: 4,
                subject: 7,
                detail: 0,
            }),
            format!(
                "Too many failed sign-in attempts, try again in {} minutes",
                verdict.retry_after_minutes()
            ),
        )
    } else if verify_credentials(ctx, &username, &password).await {
        ctx.auth_guard.succeeded(source, &username).await;
        ctx.auth_guard.record(event(Outcome::Ok)).await;
        session.set_authenticated(username.clone());
        ctx.event_bus.emit(SmtpEvent::Authenticated {
            id: conn_id,
            username,
        });
        Response::auth_ok()
    } else {
        ctx.auth_guard.failed(source, &username).await;
        ctx.auth_guard.record(event(Outcome::BadPassword)).await;
        // told why only after a password was tried, and counted as a
        // failure all the same, so this cannot be used to list accounts
        match password_cleared(ctx, &username).await {
            true => Response::new(
                535,
                Some(mailrs_smtp_proto::EnhancedCode {
                    class: 5,
                    subject: 7,
                    detail: 8,
                }),
                mailrs_auth_guard::password::cleared_notice(),
            ),
            false => Response::auth_failed(),
        }
    };
    if framed.send(resp.format()).await.is_err() {
        return SessionAction::Close;
    }
    SessionAction::Continue
}

/// Whether an administrator cleared `username`'s password; `false` when the
/// core cannot say.
async fn password_cleared(ctx: &ConnectionContext, username: &str) -> bool {
    match &ctx.credential_store {
        Some(store) => matches!(store.password_cleared(username).await, Ok(true)),
        None => false,
    }
}
