//! Modified UTF-7 mailbox names on an IMAP4rev1 connection (RFC 3501 §5.1.3).

use crate::backend::{Account, Result};
use base64::{Engine as _, engine::general_purpose::STANDARD_NO_PAD};
use std::borrow::Cow;

fn direct(c: char) -> bool {
    (' '..='~').contains(&c)
}

/// Encode an internal Unicode name for a rev1 client.
pub(super) fn encode(name: &str) -> Cow<'_, str> {
    if name.chars().all(|c| direct(c) && c != '&') {
        return Cow::Borrowed(name);
    }
    let mut out = String::with_capacity(name.len());
    let mut chars = name.chars().peekable();
    while let Some(c) = chars.next() {
        if direct(c) {
            out.push(c);
            if c == '&' {
                out.push('-');
            }
        } else {
            let mut bytes = Vec::new();
            let run =
                std::iter::once(c).chain(std::iter::from_fn(|| chars.next_if(|c| !direct(*c))));
            for c in run {
                for unit in c.encode_utf16(&mut [0; 2]) {
                    bytes.extend_from_slice(&unit.to_be_bytes());
                }
            }
            out.push('&');
            out.push_str(&STANDARD_NO_PAD.encode(bytes).replace('/', ","));
            out.push('-');
        }
    }
    Cow::Owned(out)
}

/// Decode canonical shifts. Preserve unencoded names from clients using raw UTF-8
/// and literal ampersands, which earlier Mailrs versions accepted.
pub(super) fn decode(wire: &str) -> Cow<'_, str> {
    if !wire.contains('&') {
        return Cow::Borrowed(wire);
    }
    let mut out = String::with_capacity(wire.len());
    let mut rest = wire;
    while let Some((prefix, shift)) = rest.split_once('&') {
        out.push_str(prefix);
        let Some((token, tail)) = shift.split_once('-') else {
            return Cow::Borrowed(wire);
        };
        if token.is_empty() {
            out.push('&');
        } else {
            if token.contains('/') {
                return Cow::Borrowed(wire);
            }
            let Ok(bytes) = STANDARD_NO_PAD.decode(token.replace(',', "/")) else {
                return Cow::Borrowed(wire);
            };
            let mut pairs = bytes.chunks_exact(2);
            let units = pairs.by_ref().map(|p| u16::from_be_bytes([p[0], p[1]]));
            for unit in char::decode_utf16(units) {
                match unit {
                    Ok(c) if !direct(c) && !c.is_control() => out.push(c),
                    _ => return Cow::Borrowed(wire),
                }
            }
            if !pairs.remainder().is_empty() {
                return Cow::Borrowed(wire);
            }
        }
        rest = tail;
    }
    out.push_str(rest);
    Cow::Owned(out)
}

/// Older versions stored the rev1 spelling verbatim. Prefer the Unicode
/// mailbox, while keeping existing unconverted folders selectable.
pub(super) async fn lookup<A: Account>(account: &A, wire: &str) -> Result<Option<A::Mailbox>> {
    let name = decode(wire);
    let found = account.mailbox(&name).await?;
    if found.is_none() && name != wire {
        account.mailbox(wire).await
    } else {
        Ok(found)
    }
}

/// Echo legacy spelling when lookup used the old key.
pub(super) fn response_name<'a>(stored: &'a str, requested: &'a str) -> Cow<'a, str> {
    if stored == requested && decode(requested) != requested {
        Cow::Borrowed(requested)
    } else {
        encode(stored)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn rev1_examples_and_ampersands() {
        for (name, wire) in [
            ("INBOX", "INBOX"),
            ("~peter/mail/台北/日本語", "~peter/mail/&U,BTFw-/&ZeVnLIqe-"),
            ("收据 & 📨", "&ZTZjbg- &- &2D3c6A-"),
        ] {
            assert_eq!(encode(name), wire);
            assert_eq!(decode(wire), name);
        }
    }

    #[test]
    fn legacy_literals_and_malformed_shifts_are_preserved() {
        for name in [
            "R&D",
            "領収書",
            "&A-",
            "&AAA-",
            "&AC8-",
            "&2AA-",
            "&U/BTFw-",
        ] {
            assert_eq!(decode(name), name);
        }
    }
}
