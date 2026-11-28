//! SEARCH, SORT, QUOTA, and the sequence-set arithmetic they share.

use mailrs_imap_proto::{SearchKey, format_bad, format_no, format_ok};

use super::mailbox_name;
use super::search_eval::{self, MsgView};
use super::session::{State, no};
use crate::backend::{Account, Error, Message};

/// Evaluate and project one message at a time so a query never retains the
/// mailbox's MIME bodies. Metadata-only queries skip the read entirely.
async fn matching<A: Account, T>(
    account: &A,
    mailbox: &A::Mailbox,
    messages: &[Message<A::Key>],
    keys: &[SearchKey],
    content: bool,
    project: impl Fn(&MsgView<'_, A::Key>) -> T,
) -> Result<Vec<T>, Error> {
    let highest_uid = messages.iter().map(|m| m.uid).max().unwrap_or(0);
    let mut found = Vec::new();
    for m in messages {
        let bytes = if content {
            account.read_from(mailbox, m).await?.unwrap_or_default()
        } else {
            Vec::new()
        };
        let view = MsgView::new(m, &bytes);
        if keys
            .iter()
            .all(|k| search_eval::matches_in_mailbox(k, &view, highest_uid))
        {
            found.push(project(&view));
        }
    }
    Ok(found)
}

fn listing(word: &str, numbers: impl Iterator<Item = u32>) -> String {
    let list = numbers.map(|n| n.to_string()).collect::<Vec<_>>().join(" ");
    match list.is_empty() {
        true => format!("* {word}\r\n"),
        false => format!("* {word} {list}\r\n"),
    }
}

pub(super) async fn search_response<A: Account>(
    session: &State<A>,
    tag: &str,
    criteria: &str,
    by_uid: bool,
) -> Vec<String> {
    let State::Selected {
        account,
        mailbox,
        messages,
        ..
    } = session
    else {
        return vec![format_no(tag, "not in SELECTED state")];
    };
    // full RFC 3501 grammar: implicit AND, OR / NOT, parenthesized
    // groups, HEADER / LARGER / SMALLER, dates, UID sets
    let keys = mailrs_imap_proto::parse_search_criteria(criteria);
    let content = search_eval::reads_content(&keys);
    let found = matching(&**account, mailbox, messages, &keys, content, |v| {
        if by_uid { v.msg().uid } else { v.msg().seqno }
    })
    .await;
    match found {
        Ok(numbers) => vec![
            listing("SEARCH", numbers.into_iter()),
            format_ok(tag, "SEARCH completed"),
        ],
        Err(e) => vec![no(tag, "SEARCH", &e)],
    }
}

/// `SORT (criteria) charset search-keys` (RFC 5256) — filter with the
/// same evaluator SEARCH uses, then order per criteria.
pub(super) async fn sort_response<A: Account>(
    session: &State<A>,
    tag: &str,
    criteria: &str,
    search: &str,
    by_uid: bool,
) -> Vec<String> {
    let State::Selected {
        account,
        mailbox,
        messages,
        ..
    } = session
    else {
        return vec![format_no(tag, "not in SELECTED state")];
    };
    let keys = mailrs_imap_proto::parse_search_criteria(search);
    let Some((crits, descending)) = sort_criteria(criteria) else {
        return vec![format_bad(tag, "invalid SORT criteria")];
    };
    let content = search_eval::reads_content(&keys) || search_eval::sorts_on_headers(&crits);
    let found = matching(&**account, mailbox, messages, &keys, content, |v| {
        let number = if by_uid { v.msg().uid } else { v.msg().seqno };
        (search_eval::sort_key(v, &crits), v.msg().seqno, number)
    })
    .await;
    let mut rows = match found {
        Ok(rows) => rows,
        Err(e) => return vec![no(tag, "SORT", &e)],
    };
    rows.sort_unstable_by(|(a, seq_a, _), (b, seq_b, _)| {
        for ((lhs, rhs), reverse) in a.iter().zip(b).zip(&descending) {
            let order = if *reverse { rhs.cmp(lhs) } else { lhs.cmp(rhs) };
            if !order.is_eq() {
                return order;
            }
        }
        seq_a.cmp(seq_b)
    });
    let numbers = rows.into_iter().map(|(_, _, number)| number);
    vec![listing("SORT", numbers), format_ok(tag, "SORT completed")]
}

/// RFC 5256 applies REVERSE only to the following explicit sort key.
fn sort_criteria(criteria: &str) -> Option<(Vec<search_eval::SortCrit>, Vec<bool>)> {
    let mut keys = Vec::new();
    let mut descending = Vec::new();
    let mut tokens = criteria.split_whitespace();
    while let Some(token) = tokens.next() {
        let reverse = token.eq_ignore_ascii_case("REVERSE");
        let name = if reverse { tokens.next()? } else { token };
        keys.push(search_eval::SortCrit::parse(name)?);
        descending.push(reverse);
    }
    (!keys.is_empty()).then_some((keys, descending))
}

/// `GETQUOTA` / the quota half of `GETQUOTAROOT` (RFC 2087). STORAGE
/// units are KiB per the RFC. No limit → empty resource list.
pub(super) async fn quota_response<A: Account>(
    session: &State<A>,
    tag: &str,
    mailbox: Option<&str>,
) -> Vec<String> {
    let Some(account) = session.account() else {
        return vec![format_no(tag, "not authenticated")];
    };
    let verb = if mailbox.is_some() {
        "GETQUOTAROOT"
    } else {
        "GETQUOTA"
    };
    let mut lines = Vec::new();
    if let Some(name) = mailbox {
        match mailbox_name::lookup(account.as_ref(), name).await {
            Ok(Some(folder)) => lines.push(mailrs_imap_proto::format_quotaroot(
                &mailbox_name::response_name(account.mailbox_name(&folder), name),
                "",
            )),
            Ok(None) => return vec![format_no(tag, "[NONEXISTENT] no such mailbox")],
            Err(e) => return vec![no(tag, verb, &e)],
        }
    }
    let quota = match account.quota().await {
        Ok(q) => q,
        Err(e) => return vec![no(tag, verb, &e)],
    };
    let line = match quota.limit > 0 {
        true => format!(
            "* QUOTA \"\" (STORAGE {} {})\r\n",
            quota.used / 1024,
            quota.limit / 1024
        ),
        false => "* QUOTA \"\" ()\r\n".to_string(),
    };
    lines.push(line);
    lines.push(format_ok(tag, &format!("{verb} completed")));
    lines
}

/// Expand an IMAP sequence set (`1:5`, `*`, `2,5,8:10`) to matching
/// messages. Uses seqno when `by_uid` is false, UID otherwise.
pub(super) fn expand_sequence<K: Clone>(
    spec: &str,
    messages: &[Message<K>],
    by_uid: bool,
) -> Vec<Message<K>> {
    let number = |m: &Message<K>| if by_uid { m.uid } else { m.seqno };
    let highest = messages.iter().map(number).max().unwrap_or(0);
    let ranges: Vec<_> = spec
        .split(',')
        .filter_map(|part| bounds(part, highest))
        .collect();
    messages
        .iter()
        .filter(|m| ranges.iter().any(|range| range.contains(&number(m))))
        .cloned()
        .collect()
}

/// A wire range has inclusive, unordered endpoints; the star is the
/// largest assigned value in the selected mailbox.
pub(super) fn bounds(part: &str, highest: u32) -> Option<std::ops::RangeInclusive<u32>> {
    let bound = |s: &str| match s {
        "*" => Some(highest),
        n => n.parse::<u32>().ok().filter(|&n| n != 0),
    };
    let part = part.trim();
    let (first, last) = part.split_once(':').unwrap_or((part, part));
    let (first, last) = (bound(first)?, bound(last)?);
    Some(first.min(last)..=first.max(last))
}
