//! Mailbox-level commands: LIST, SELECT / EXAMINE, CLOSE.

use std::collections::{BTreeMap, HashSet};

use mailrs_imap_proto::{
    format_bad, format_exists, format_flags, format_list, format_no, format_ok, format_recent,
    special_use_flag,
};

use super::flags::flags_to_imap;
use super::mailbox_name;
use super::session::{State, no};
use super::store::{announce, deleted, refresh};
use crate::backend::{Account, Selected};

/// LIST enumerates all folders. LSUB applies the account’s saved subscriptions.
pub(super) async fn list_response<A: Account>(
    session: &State<A>,
    tag: &str,
    reference: &str,
    pattern: &str,
    word: &str,
) -> Vec<String> {
    let Some(account) = session.account() else {
        return vec![format_no(tag, "not authenticated")];
    };
    if pattern.is_empty() && word == "LIST" {
        return vec![
            format_list("\\Noselect", "/", ""),
            format_ok(tag, "LIST completed"),
        ];
    }
    let names = match account.mailbox_names().await {
        Ok(n) => n,
        Err(e) => return vec![no(tag, word, &e)],
    };
    let hidden = if word == "LSUB" {
        match account.unsubscribed().await {
            Ok(names) => names.into_iter().collect(),
            Err(e) => return vec![no(tag, word, &e)],
        }
    } else {
        HashSet::new()
    };
    // Keep legacy keys reachable at their old rev1 spelling. When both keys
    // exist, give each a distinct name on the wire.
    let keys: HashSet<_> = names.iter().map(String::as_str).collect();
    let wire = |key: &str| {
        let decoded = mailbox_name::decode(key);
        if decoded != key && !keys.contains(decoded.as_ref()) {
            key.to_owned()
        } else {
            mailbox_name::encode(key).into_owned()
        }
    };
    let wire_names = names.iter().map(|n| wire(n)).collect::<Vec<_>>();
    let hidden = hidden.into_iter().map(|n| wire(&n)).collect();
    let mut out = list_entries(&wire_names, reference, pattern, word, &hidden);
    out.push(format_ok(tag, &format!("{word} completed")));
    out
}

// The Base64 alphabet in a rev1 shift is case-sensitive, even when the
// printable ASCII portions of mailbox names are matched without case.
fn comparison_key(wire: &str) -> String {
    mailbox_name::decode(wire).to_ascii_lowercase()
}

fn list_entries(
    names: &[String],
    reference: &str,
    pattern: &str,
    word: &str,
    hidden: &HashSet<String>,
) -> Vec<String> {
    let has_junk = names.iter().any(|name| name.eq_ignore_ascii_case("Junk"));

    let mut parents = BTreeMap::new();
    for name in names {
        let subscribed = !hidden.contains(name);
        for (index, _) in name.match_indices('/') {
            if index > 0 {
                let parent = &name[..index];
                let entry = parents
                    .entry(comparison_key(parent))
                    .or_insert((parent, false));
                entry.1 |= subscribed;
            }
        }
    }
    let reference = comparison_key(reference);
    let pattern_key = comparison_key(pattern);
    let matches = |name: &str| {
        comparison_key(name)
            .strip_prefix(&reference)
            .is_some_and(|suffix| match_wildcard(suffix, &pattern_key))
    };
    let mut out = Vec::new();
    let visible = names.iter().filter(|name| !hidden.contains(*name));
    for name in visible.clone().filter(|name| matches(name)) {
        let children = if parents.contains_key(&comparison_key(name)) {
            "\\HasChildren"
        } else {
            "\\HasNoChildren"
        };
        // Only Mailrs's top-level system folders have delivery or filing roles.
        let role = if name.contains(['/', '.']) || (has_junk && name.eq_ignore_ascii_case("Spam")) {
            ""
        } else {
            special_use_flag(name)
        };
        let flags = format!("{children}{role}");
        out.push(format_list(&flags, "/", name).replacen("LIST", word, 1));
    }
    // LIST includes matching hierarchy nodes even when the parent itself cannot
    // be selected. LSUB synthesizes unsubscribed parents only for a % listing.
    if word == "LIST" || pattern.ends_with('%') {
        let selectable: HashSet<_> = visible.map(|name| comparison_key(name)).collect();
        for (key, (parent, has_subscribed_descendant)) in parents {
            if has_subscribed_descendant && !selectable.contains(&key) && matches(parent) {
                out.push(
                    format_list("\\Noselect \\HasChildren", "/", parent).replacen("LIST", word, 1),
                );
            }
        }
    }
    out
}

/// A star spans hierarchy delimiters; a percent wildcard stays on one level.
pub(super) fn match_wildcard(name: &str, pattern: &str) -> bool {
    let name: Vec<_> = name.to_ascii_lowercase().chars().collect();
    // reachable[i] means the pattern so far matches the first i characters.
    let mut reachable = vec![false; name.len() + 1];
    reachable[0] = true;
    for pattern_char in pattern.to_ascii_lowercase().chars() {
        match pattern_char {
            '*' | '%' => {
                for (i, &ch) in name.iter().enumerate() {
                    reachable[i + 1] |= reachable[i] && (pattern_char == '*' || ch != '/');
                }
            }
            literal => {
                for (i, &ch) in name.iter().enumerate().rev() {
                    reachable[i + 1] = reachable[i] && ch == literal;
                }
                reachable[0] = false;
            }
        }
    }
    reachable[name.len()]
}

fn select_lines<K>(sel: &Selected<K>, read_only: bool, writable: bool) -> Vec<String> {
    let flags_line = match writable {
        true => format_flags(&["\\Seen", "\\Answered", "\\Flagged", "\\Deleted", "\\Draft"]),
        false => format_flags(&[]),
    };
    let permanent = match read_only {
        true => "* OK [PERMANENTFLAGS ()] Read-only\r\n".to_string(),
        false => {
            "* OK [PERMANENTFLAGS (\\Seen \\Answered \\Flagged \\Deleted \\Draft)] Limited\r\n"
                .to_string()
        }
    };
    vec![
        flags_line,
        format_exists(sel.messages.len() as u32),
        format_recent(sel.recent),
        format!("* OK [UIDVALIDITY {}] Version 1\r\n", sel.uidvalidity),
        format!("* OK [UIDNEXT {}] Predicted next UID\r\n", sel.uidnext),
        format!("* OK [HIGHESTMODSEQ {}] Modseq\r\n", sel.highest_modseq),
        permanent,
    ]
}

/// The untagged QRESYNC delta: uids vanished and messages changed since
/// the modseq the client last saw.
async fn qresync_delta<A: Account>(
    account: &A,
    mailbox: &A::Mailbox,
    sel: &Selected<A::Key>,
    client_ms: u64,
) -> Result<Vec<String>, crate::backend::Error> {
    let mut lines = Vec::new();
    let vanished = account.vanished_since(mailbox, client_ms).await?;
    if !vanished.is_empty() {
        let list = vanished
            .iter()
            .map(u32::to_string)
            .collect::<Vec<_>>()
            .join(",");
        lines.push(format!("* VANISHED (EARLIER) {list}\r\n"));
    }
    for m in sel.messages.iter().filter(|m| m.modseq > client_ms) {
        lines.push(format!(
            "* {} FETCH (UID {} FLAGS ({}) MODSEQ ({}))\r\n",
            m.seqno,
            m.uid,
            flags_to_imap(&m.flags),
            m.modseq
        ));
    }
    Ok(lines)
}

pub(super) async fn select<A: Account>(
    session: &mut State<A>,
    tag: &str,
    mailbox: &str,
    examine: bool,
    params: Option<(u32, u64)>,
) -> Vec<String> {
    let Some(account) = session.account().cloned() else {
        return vec![format_no(tag, "not authenticated")];
    };
    // Opening another mailbox closes the previous selection even if opening fails.
    *session = State::Authed {
        account: account.clone(),
    };
    let verb = if examine { "EXAMINE" } else { "SELECT" };
    let mb = match mailbox_name::lookup(account.as_ref(), mailbox).await {
        Ok(Some(mb)) => mb,
        Ok(None) => return vec![format_no(tag, "no such mailbox")],
        Err(e) => return vec![no(tag, verb, &e)],
    };
    let sel = match account.select(&mb).await {
        Ok(s) => s,
        Err(e) => return vec![no(tag, verb, &e)],
    };
    let writable = account.read_only().is_none();
    let read_only = examine || !writable;
    let mut out = select_lines(&sel, read_only, writable);
    // only when the client ENABLEd it, supplied params, and its cached
    // uidvalidity still matches
    if let Some((client_uv, client_ms)) = params
        && client_uv == sel.uidvalidity
    {
        match qresync_delta(&*account, &mb, &sel, client_ms).await {
            Ok(lines) => out.extend(lines),
            Err(e) => return vec![no(tag, verb, &e)],
        }
    }
    out.push(match read_only {
        true => format_ok(tag, &format!("[READ-ONLY] {verb} completed")),
        false => format_ok(tag, "[READ-WRITE] SELECT completed"),
    });
    *session = State::Selected {
        account,
        mailbox: mb,
        messages: sel.messages,
        read_only,
    };
    out
}

/// RFC 3691: leave the mailbox without expunging anything.
pub(super) fn unselect<A: Account>(session: &mut State<A>, tag: &str) -> Vec<String> {
    let State::Selected { account, .. } = session else {
        return vec![format_bad(tag, "not in SELECTED state")];
    };
    *session = State::Authed {
        account: account.clone(),
    };
    vec![format_ok(tag, "UNSELECT completed")]
}

/// RFC 3501 §6.4.2: a mailbox opened read-write loses its `\Deleted`
/// messages, and no `EXPUNGE` is sent for them. When one cannot be
/// removed the mailbox stays selected.
pub(super) async fn close<A: Account>(
    session: &mut State<A>,
    tag: &str,
    qresync: bool,
) -> Vec<String> {
    let State::Selected {
        account,
        mailbox,
        messages,
        read_only,
    } = &*session
    else {
        return vec![format_bad(tag, "not in SELECTED state")];
    };
    let account = account.clone();
    if !*read_only {
        let doomed = deleted(messages);
        let gone = account.expunge(mailbox, &doomed).await;
        if let Some(e) = gone.failed {
            // still selected, so the client is told what did go
            let removed: Vec<_> = doomed
                .into_iter()
                .filter(|m| gone.removed.contains(&m.uid))
                .collect();
            let mut out = announce(&removed, qresync);
            out.push(match refresh(session).await {
                Ok(()) => no(tag, "CLOSE", &e),
                Err(r) => no(tag, "CLOSE", &r),
            });
            return out;
        }
    }
    *session = State::Authed { account };
    vec![format_ok(tag, "CLOSE completed")]
}

#[cfg(test)]
mod tests {
    use super::match_wildcard;

    #[test]
    fn wildcard_matches_star() {
        assert!(match_wildcard("INBOX", "*"));
        assert!(match_wildcard("Sent", "*"));
        assert!(match_wildcard("Work.Client", "*"));
    }

    #[test]
    fn wildcard_matches_percent() {
        assert!(match_wildcard("INBOX", "%"));
        assert!(match_wildcard("Work.Client", "%"));
        assert!(!match_wildcard("Work/Client", "%"));
        assert!(match_wildcard("Work/Client", "work/%"));
        assert!(match_wildcard("Work/Client/2026", "work/*"));
        assert!(!match_wildcard("Work/Client/2026", "work/%"));
        assert!(match_wildcard("Drafts", "*s"));
        assert!(match_wildcard("Sent Items", "*t*s"));
    }

    #[test]
    fn wildcard_matches_prefix() {
        assert!(match_wildcard("Sent", "S*"));
        assert!(!match_wildcard("Draft", "S*"));
    }
}

#[cfg(test)]
mod listing_tests {
    use super::list_entries;

    #[test]
    fn international_parent_names_preserve_shift_case() {
        // &ZeU- and &zeU- differ in just one Base64 letter.
        let names = ["&ZeU-/First", "&zeU-/Other"].map(String::from);
        let hidden = Default::default();
        let parents = list_entries(&names, "", "%", "LIST", &hidden);
        assert_eq!(parents.len(), 2);
        let children = list_entries(&names, "&ZeU-/", "%", "LIST", &hidden);
        assert_eq!(children.len(), 1);
        assert!(children[0].contains("First"));
    }

    #[test]
    fn browse_nested_mailboxes_relative_to_a_literal_reference() {
        let hidden = Default::default();
        let names = [
            "Inbox",
            "Work",
            "Work/Sent",
            "Work/Old/2024",
            "Work/Old/2025",
            "W%/Exact",
        ]
        .map(String::from);
        let rows = list_entries(&names, "Work/", "%", "LIST", &hidden);
        assert_eq!(
            rows,
            [
                "* LIST (\\HasNoChildren) \"/\" Work/Sent\r\n",
                "* LIST (\\Noselect \\HasChildren) \"/\" Work/Old\r\n",
            ]
        );
        assert!(list_entries(&names, "Absent/", "*", "LIST", &hidden).is_empty());
        assert_eq!(
            list_entries(&names, "W%/", "*", "LSUB", &hidden),
            ["* LSUB (\\HasNoChildren) \"/\" \"W%/Exact\"\r\n",]
        );
        assert!(
            list_entries(&names, "", "%", "LIST", &hidden)
                .iter()
                .any(|row| row.contains("(\\HasChildren)") && row.ends_with(" Work\r\n"))
        );
        for pattern in ["*", "Old", "O*d"] {
            let rows = list_entries(&names, "Work/", pattern, "LIST", &hidden);
            assert_eq!(
                rows.iter()
                    .filter(|row| row.ends_with(" Work/Old\r\n"))
                    .count(),
                1,
                "{pattern}: {rows:?}"
            );
        }
        assert!(list_entries(&names, "Work/", "Old", "LSUB", &hidden).is_empty());
        let mixed_case = ["Projects", "projects/Travel", "PROJECTS/Orders"].map(String::from);
        assert_eq!(
            list_entries(&mixed_case, "", "%", "LIST", &hidden),
            ["* LIST (\\HasChildren) \"/\" Projects\r\n"]
        );
        let subscribed = ["Work/Old/2025".to_owned()];
        assert_eq!(
            list_entries(&subscribed, "Work/", "%", "LSUB", &hidden),
            ["* LSUB (\\Noselect \\HasChildren) \"/\" Work/Old\r\n",]
        );
    }
}
