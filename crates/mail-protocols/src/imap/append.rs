//! APPEND (RFC 3501 §6.3.11): the literal is read here, not by the
//! command parser.

use futures_util::{SinkExt, StreamExt};
use mailrs_imap_codec::ImapInput;
use mailrs_imap_proto::{format_bad, format_no, format_ok};
use tokio::io::{AsyncRead, AsyncWrite};

use super::flags::parse_imap_flags;
use super::mailbox_name;
use super::session::{Io, State, no};
use crate::backend::{Account, Filed};

pub(super) async fn append_flow<A, S>(
    session: &State<A>,
    tag: &str,
    framed: &mut Io<S>,
    mailbox: &str,
    flags: Option<&str>,
    literal_size: u32,
) -> Vec<String>
where
    A: Account,
    S: AsyncRead + AsyncWrite + Send + Unpin,
{
    let Some(account) = session.account().cloned() else {
        return vec![format_no(tag, "not authenticated")];
    };
    let dest = match mailbox_name::lookup(account.as_ref(), mailbox).await {
        Ok(Some(d)) => d,
        Ok(None) => return vec![format_no(tag, "no such mailbox")],
        Err(e) => return vec![no(tag, "APPEND", &e)],
    };
    let limit = framed.codec().max_literal();
    if literal_size > limit {
        // refused before the client is asked to send it
        return vec![format_no(
            tag,
            &format!("[TOOBIG] messages are limited to {limit} bytes"),
        )];
    }
    let Some((flags, internal_date)) = attributes(flags.unwrap_or_default()) else {
        return vec![format_bad(tag, "invalid APPEND flags or date")];
    };
    framed.codec_mut().expect_literal(literal_size);
    if framed
        .send(b"+ Ready for literal data\r\n".to_vec())
        .await
        .is_err()
    {
        return vec![format_no(tag, "network error")];
    }
    let bytes = match framed.next().await {
        Some(Ok(ImapInput::LiteralData(bytes))) => bytes,
        _ => return vec![format_no(tag, "expected literal data")],
    };
    let flags = parse_imap_flags(flags);
    // RFC 8601 §5: the client wrote this message; a header in it naming
    // this server was not this server's
    let bytes =
        mailrs_rfc5322::auth_results::without_claiming(&bytes, account.authserv_id()).into_owned();
    // a client that submitted over SMTP files its own copy in Sent next;
    // one copy is kept, as Gmail does, and it is the client's: it can hold
    // what was not submitted, a Bcc above all
    let mut existing = None;
    if account.mailbox_name(&dest).eq_ignore_ascii_case("Sent") {
        match account.filed_copy(&dest, &bytes).await {
            Ok(Some(copy)) if !copy.submitted => return vec![appended(tag, copy.filed)],
            Ok(copy) => existing = copy,
            Err(e) => return vec![no(tag, "APPEND", &e)],
        }
    }
    let filed = match existing {
        Some(copy) => {
            account
                .replace_submitted(&dest, copy.filed, bytes, flags, internal_date)
                .await
        }
        None => account.append(&dest, bytes, flags, internal_date).await,
    };
    match filed {
        Ok(filed) => vec![appended(tag, filed)],
        Err(e) => {
            tracing::warn!(err = %e, "imap: APPEND failed");
            vec![format_no(tag, &format!("append failed: {e}"))]
        }
    }
}

fn appended(tag: &str, filed: Filed) -> String {
    format_ok(
        tag,
        &format!(
            "[APPENDUID {} {}] APPEND completed",
            filed.uidvalidity, filed.uid
        ),
    )
}

/// APPEND accepts an optional parenthesized flag list followed by an
/// optional quoted date-time. Parse both before requesting the literal.
fn attributes(input: &str) -> Option<(&str, Option<i64>)> {
    let input = input.trim();
    let (flags, date) = match input.strip_prefix('(') {
        Some(rest) => rest.split_once(')')?,
        None => ("", input),
    };
    let date = date.trim();
    if date.is_empty() {
        return Some((flags, None));
    }
    let value = date.strip_prefix('"')?.strip_suffix('"')?;
    let parsed =
        chrono::DateTime::parse_from_str(value.trim_start(), "%d-%b-%Y %H:%M:%S %z").ok()?;
    Some((flags, Some(parsed.timestamp())))
}
