//! Signed-in submission may only use From addresses its account may send
//! as, the same rule the web send applies
//! (`EffectivePermissionsResponse::may_send_as`). Both the envelope sender
//! and the `From:` header are checked, once the message is in, and every
//! decision is logged with the account, both addresses and the client.
//!
//! A null envelope sender (`MAIL FROM:<>`) is refused: it is for
//! notifications a server sends itself, and the outbound queue cannot send
//! a job without a sender.
//!
//! A namespace's sandbox login keeps its mail in the sandbox, and may use
//! only its own namespace's addresses. A login known only to `users.toml`
//! has no permissions to ask for and may use only its own address.

use std::net::IpAddr;

use mailrs_core_api::method::admin::EffectivePermissionsResponse;
use mailrs_core_sidestate::families::mock;
use mailrs_smtp_proto::response::Response;
use mailrs_smtp_proto::session::State;

use super::super::super::ConnectionContext;
use super::super::reply::code;
use crate::config::SubmissionFromCheck;

pub(super) enum SenderGate {
    /// `mask` when the envelope or `From:` is one of the account's masked
    /// addresses (the one in `From:` first): the trace must then not name
    /// the client or its address.
    /// `envelope` is the sender to queue under instead of the one given:
    /// the mask in `From:`, so the recipient's Return-Path does not name the
    /// account it hides.
    Pass {
        mask: Option<String>,
        envelope: Option<String>,
    },
    Refuse(Response),
}

#[derive(Debug, PartialEq, Eq)]
enum Verdict {
    Allowed,
    Refused(&'static str),
    /// The account's permissions could not be read.
    Unknown(String),
}

pub(super) async fn check(
    state: &State,
    reverse_path: &str,
    message: &[u8],
    client: IpAddr,
    ctx: &ConnectionContext,
) -> SenderGate {
    let Some(user) = username(state) else {
        return SenderGate::Pass {
            mask: None,
            envelope: None,
        };
    };
    let envelope = reverse_path.trim().trim_matches(['<', '>']).trim();
    let header = mailrs_inbound::identity::from_address(message);
    let (verdict, mask) = decide(user, envelope, &header, ctx).await;
    let header_is_mask = mask.as_deref() == Some(header.as_str());
    let queue_as = queue_as(envelope, &header, header_is_mask);
    let enforce = ctx.submission_from_check == SubmissionFromCheck::Enforce;
    match &verdict {
        Verdict::Allowed => tracing::info!(
            event = "submission_sender",
            user,
            envelope,
            header_from = %header,
            %client,
            verdict = "allowed",
        ),
        Verdict::Refused(reason) => tracing::warn!(
            event = "submission_sender",
            user,
            envelope,
            header_from = %header,
            %client,
            verdict = if enforce { "refused" } else { "would_refuse" },
            reason,
        ),
        Verdict::Unknown(error) => tracing::warn!(
            event = "submission_sender",
            user,
            envelope,
            header_from = %header,
            %client,
            verdict = if enforce { "deferred" } else { "would_defer" },
            reason = "permissions unreadable",
            error = %error,
        ),
    }
    match (verdict, enforce) {
        (Verdict::Allowed, _) | (_, false) => SenderGate::Pass {
            mask,
            envelope: queue_as,
        },
        (Verdict::Refused(reason), true) => SenderGate::Refuse(refusal(user, reason)),
        (Verdict::Unknown(_), true) => SenderGate::Refuse(Response::new(
            451,
            Some(code(4, 3, 0)),
            "cannot check the sender right now, try again later",
        )),
    }
}

const NULL_SENDER: &str = "null sender";

fn refusal(user: &str, reason: &str) -> Response {
    let text = match reason {
        NULL_SENDER => "null sender not allowed on submission".to_string(),
        _ => format!("{user} may not send as this address: {reason}"),
    };
    Response::new(550, Some(code(5, 7, 1)), text)
}

/// The signed-in account. By the time DATA is answered the session has
/// already moved back to `Authenticated`, so that is the state this sees.
fn username(state: &State) -> Option<&str> {
    match state {
        State::Authenticated { username, .. } => Some(username),
        State::MailFrom { username, .. } | State::RcptTo { username, .. } => username.as_deref(),
        _ => None,
    }
}

/// The verdict, and which of the two addresses is one of the account's
/// masks: `From:` if it is one, else the envelope if that is.
async fn decide(
    user: &str,
    envelope: &str,
    header: &str,
    ctx: &ConnectionContext,
) -> (Verdict, Option<String>) {
    if crate::smtp_session::credentials::sandbox_namespace(user).is_some() {
        return (judge(user, envelope, header, Ok(None)), None);
    }
    let perms = match &ctx.credential_store {
        Some(store) => store
            .effective_permissions(user)
            .await
            .map_err(|e| e.to_string()),
        None => Ok(None),
    };
    let mask = match &perms {
        Ok(Some(p)) => [header, envelope]
            .into_iter()
            .find(|a| is_mask(p, a))
            .map(str::to_string),
        _ => None,
    };
    (judge(user, envelope, header, perms), mask)
}

/// The sender to queue under when `From:` is the account's mask and the
/// envelope says something else, as a client set to the account's own
/// address would.
fn queue_as(envelope: &str, header: &str, header_is_mask: bool) -> Option<String> {
    (header_is_mask && !header.eq_ignore_ascii_case(envelope)).then(|| header.to_string())
}

fn is_mask(perms: &EffectivePermissionsResponse, address: &str) -> bool {
    perms
        .masks
        .iter()
        .any(|m| m.trim().eq_ignore_ascii_case(address.trim()))
}

/// `perms` is what the core says `user` may do: `Ok(None)` for a login it
/// does not know (a sandbox, or a `users.toml` entry).
fn judge(
    user: &str,
    envelope: &str,
    header: &str,
    perms: Result<Option<EffectivePermissionsResponse>, String>,
) -> Verdict {
    if envelope.is_empty() {
        return Verdict::Refused(NULL_SENDER);
    }
    if let Some(ns) = crate::smtp_session::credentials::sandbox_namespace(user) {
        let ours = |a: &str| a.is_empty() || mock::parse(a).is_some_and(|m| m.namespace == ns);
        return verdict_for(ours(envelope), ours(header));
    }
    let perms = match perms {
        Ok(p) => p,
        Err(e) => return Verdict::Unknown(e),
    };
    let may = |a: &str| match &perms {
        _ if a.is_empty() => true,
        Some(p) => p.may_send_as(a),
        None => a.eq_ignore_ascii_case(user),
    };
    verdict_for(may(envelope), may(header))
}

/// A message without `From:` has no header address to check; the caller
/// passes it as allowed.
fn verdict_for(envelope_ok: bool, header_ok: bool) -> Verdict {
    match (envelope_ok, header_ok) {
        (true, true) => Verdict::Allowed,
        (false, _) => Verdict::Refused("envelope sender"),
        (true, false) => Verdict::Refused("From header"),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn perms(
        is_super: bool,
        send_as: &[&str],
    ) -> Result<Option<EffectivePermissionsResponse>, String> {
        Ok(Some(EffectivePermissionsResponse {
            denied_permissions: Vec::new(),
            address: "xiaxi@golia.jp".into(),
            permissions: Vec::new(),
            groups: Vec::new(),
            is_super,
            send_as: send_as.iter().map(|s| s.to_string()).collect(),
            masks: Vec::new(),
        }))
    }

    const ME: &str = "xiaxi@golia.jp";

    /// A mask in `From:` stands in the envelope too, so the recipient's
    /// Return-Path does not name the account; anything else is left alone.
    #[test]
    fn a_mask_in_from_is_queued_as_the_envelope() {
        let mask = "amber.otter.000042@golia.jp";
        assert_eq!(queue_as(ME, mask, true).as_deref(), Some(mask));
        assert_eq!(queue_as(mask, mask, true), None);
        assert_eq!(queue_as(ME, "team@golia.jp", false), None);
        let p = perms(false, &[]).unwrap().unwrap();
        let p = EffectivePermissionsResponse {
            masks: vec![mask.into()],
            ..p
        };
        assert!(is_mask(&p, "Amber.Otter.000042@golia.jp"));
        assert!(!is_mask(&p, ME));
        assert_eq!(judge(ME, ME, mask, Ok(Some(p))), Verdict::Allowed);
    }

    /// The state the DATA handler is called in, taken from the session
    /// itself rather than assumed: a gate that reads the wrong variant
    /// waves every submission through.
    #[test]
    fn the_login_is_found_in_the_state_data_is_handled_in() {
        use mailrs_smtp_proto::session::{Event, Session, SessionConfig};
        let mut session = Session::new("mx.test", SessionConfig::default());
        let ehlo = mailrs_smtp_proto::parse_command("EHLO client.test").unwrap();
        session.handle_command(&ehlo);
        session.set_authenticated(ME.into());
        for line in [
            "MAIL FROM:<lihao@golia.jp>",
            "RCPT TO:<a@example.com>",
            "DATA",
        ] {
            let cmd = mailrs_smtp_proto::parse_command(line).unwrap();
            let ev = session.handle_command(&cmd);
            if line == "DATA" {
                assert!(matches!(ev, Event::NeedData { .. }));
            }
        }
        assert_eq!(username(&session.state), Some(ME));
        assert_eq!(username(&State::Connected), None);
    }

    #[test]
    fn an_account_sends_as_itself_and_its_grants() {
        assert_eq!(judge(ME, ME, ME, perms(false, &[])), Verdict::Allowed);
        assert_eq!(
            judge(
                ME,
                "Xiaxi@Golia.jp",
                "team@golia.jp",
                perms(false, &["team@golia.jp"])
            ),
            Verdict::Allowed
        );
    }

    #[test]
    fn a_guessed_password_cannot_send_as_someone_else() {
        assert_eq!(
            judge(ME, "lihao@golia.jp", ME, perms(false, &[])),
            Verdict::Refused("envelope sender")
        );
        assert_eq!(
            judge(ME, ME, "noreply@golia.jp", perms(false, &[])),
            Verdict::Refused("From header")
        );
    }

    #[test]
    fn administrative_role_does_not_authorize_envelope_or_header() {
        assert_eq!(
            judge(ME, "ceo@golia.jp", ME, perms(true, &[])),
            Verdict::Refused("envelope sender")
        );
        assert_eq!(
            judge(ME, ME, "anyone@else.test", perms(true, &[])),
            Verdict::Refused("From header")
        );
        assert_eq!(
            judge(ME, ME, "team@golia.jp", perms(true, &["team@golia.jp"])),
            Verdict::Allowed
        );
    }

    #[test]
    fn a_message_without_from_checks_only_the_envelope() {
        assert_eq!(judge(ME, ME, "", perms(false, &[])), Verdict::Allowed);
        assert_eq!(
            judge(ME, "lihao@golia.jp", "", perms(false, &[])),
            Verdict::Refused("envelope sender")
        );
    }

    /// Accepted, it became a queued job with no sender, which the outbound
    /// queue fails without sending.
    #[test]
    fn a_null_sender_is_refused_for_every_kind_of_login() {
        for verdict in [
            judge(ME, "", ME, perms(false, &[])),
            judge(ME, "", ME, perms(true, &[])),
            judge("sentori@golia.jp", "", "sentori@golia.jp", Ok(None)),
            judge("demo@mock.golia.jp", "", "", Ok(None)),
            judge(ME, "", ME, Err("core down".into())),
        ] {
            assert_eq!(verdict, Verdict::Refused(NULL_SENDER));
        }
        let r = refusal(ME, NULL_SENDER);
        assert_eq!(r.code, 550);
        assert!(
            r.format()
                .contains("5.7.1 null sender not allowed on submission"),
            "{}",
            r.format()
        );
        assert!(
            refusal(ME, "From header")
                .format()
                .contains("may not send as")
        );
    }

    #[test]
    fn a_login_the_core_does_not_know_sends_only_as_itself() {
        assert_eq!(
            judge("sentori@golia.jp", "sentori@golia.jp", "", Ok(None)),
            Verdict::Allowed
        );
        assert_eq!(
            judge("sentori@golia.jp", "noreply@golia.jp", "", Ok(None)),
            Verdict::Refused("envelope sender")
        );
    }

    #[test]
    fn unreadable_permissions_defer_rather_than_guess() {
        assert_eq!(
            judge(ME, ME, ME, Err("core down".into())),
            Verdict::Unknown("core down".into())
        );
    }
}
