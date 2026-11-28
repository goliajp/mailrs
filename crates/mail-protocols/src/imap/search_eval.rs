//! SEARCH / SORT evaluation over a selected mailbox.
//!
//! Header keys scan fields up to the body separator. The caller reads each message once per
//! command, and only for keys or sort criteria that use its content.

use mailrs_imap_proto::SearchKey;

use crate::backend::{Flag, Message};

/// One message and its bytes, for one SEARCH/SORT pass.
pub struct MsgView<'a, K> {
    msg: &'a Message<K>,
    raw: &'a [u8],
}

impl<'a, K> MsgView<'a, K> {
    /// `raw` may be empty when no key reads the content.
    pub fn new(msg: &'a Message<K>, raw: &'a [u8]) -> Self {
        Self { msg, raw }
    }

    pub fn msg(&self) -> &'a Message<K> {
        self.msg
    }

    fn full(&self) -> &[u8] {
        self.raw
    }

    fn header_values<'b>(&'b self, name: &'b str) -> impl Iterator<Item = String> + 'b {
        mailrs_rfc5322::Message::new(self.raw)
            .headers()
            .filter(move |field| field.name.eq_ignore_ascii_case(name))
            .map(|field| {
                let unfolded;
                let value = if field.value.contains(&b'\n') {
                    unfolded = field
                        .value
                        .split(|&b| b == b'\n')
                        .map(<[u8]>::trim_ascii)
                        .collect::<Vec<_>>()
                        .join(&b' ');
                    &unfolded[..]
                } else {
                    field.value.trim_ascii()
                };
                mailrs_rfc2047::decode(value).into_owned()
            })
    }

    pub fn header(&self, name: &str) -> Option<String> {
        self.header_values(name).next()
    }

    fn header_contains(&self, name: &str, needle: &str) -> bool {
        let needle = needle.to_lowercase();
        self.header_values(name)
            .any(|value| value.to_lowercase().contains(&needle))
    }

    fn sent_date(&self) -> Option<chrono::DateTime<chrono::FixedOffset>> {
        let message = mailrs_rfc5322::Message::new(self.raw);
        chrono::DateTime::parse_from_rfc2822(message.header_str("Date")?).ok()
    }

    fn sent_day(&self) -> Option<i64> {
        let date = self.sent_date()?;
        // IMAP sent-date searches compare the sender's calendar day, ignoring the zone.
        Some(
            date.date_naive()
                .and_hms_opt(0, 0, 0)?
                .and_utc()
                .timestamp(),
        )
    }

    fn has_flag(&self, f: Flag) -> bool {
        self.msg.flags.contains(&f)
    }
}

/// Evaluate a key in a mailbox containing only this message.
pub fn matches<K>(key: &SearchKey, v: &MsgView<'_, K>) -> bool {
    matches_in_mailbox(key, v, v.msg.uid)
}

/// Evaluate a key using the highest assigned UID in the selected mailbox.
pub fn matches_in_mailbox<K>(key: &SearchKey, v: &MsgView<'_, K>, highest_uid: u32) -> bool {
    match key {
        SearchKey::All => true,
        SearchKey::Seen => v.has_flag(Flag::Seen),
        SearchKey::Unseen => !v.has_flag(Flag::Seen),
        SearchKey::Flagged => v.has_flag(Flag::Flagged),
        SearchKey::Unflagged => !v.has_flag(Flag::Flagged),
        SearchKey::Answered => v.has_flag(Flag::Replied),
        SearchKey::Unanswered => !v.has_flag(Flag::Replied),
        SearchKey::Deleted => v.has_flag(Flag::Trashed),
        SearchKey::Undeleted => !v.has_flag(Flag::Trashed),
        SearchKey::Draft => v.has_flag(Flag::Draft),
        SearchKey::Undraft => !v.has_flag(Flag::Draft),
        // fresh scans have no session-recent tracking — approximate
        // RECENT/NEW as "unseen", the practical client intent
        SearchKey::Recent => !v.has_flag(Flag::Seen),
        SearchKey::From(s) => v.header_contains("From", s),
        SearchKey::To(s) => v.header_contains("To", s),
        SearchKey::Subject(s) => v.header_contains("Subject", s),
        SearchKey::Header(name, s) => v.header_contains(name, s),
        SearchKey::Text(s) => {
            let hay = String::from_utf8_lossy(v.full()).to_lowercase();
            hay.contains(&s.to_lowercase())
        }
        SearchKey::Body(s) => {
            let raw = v.full();
            let split = raw
                .windows(4)
                .position(|w| w == b"\r\n\r\n")
                .map(|p| p + 4)
                .or_else(|| raw.windows(2).position(|w| w == b"\n\n").map(|p| p + 2))
                .unwrap_or(0);
            let hay = String::from_utf8_lossy(&raw[split..]).to_lowercase();
            hay.contains(&s.to_lowercase())
        }
        SearchKey::Since(ts) => v.msg.internal_date >= *ts,
        SearchKey::Before(ts) => v.msg.internal_date < *ts,
        SearchKey::On(ts) => v.msg.internal_date >= *ts && v.msg.internal_date < *ts + 86_400,
        SearchKey::SentSince(ts) => v.sent_day().is_some_and(|day| day >= *ts),
        SearchKey::SentBefore(ts) => v.sent_day().is_some_and(|day| day < *ts),
        SearchKey::SentOn(ts) => v.sent_day() == Some(*ts),
        SearchKey::Larger(n) => v.msg.size > *n as u64,
        SearchKey::Smaller(n) => v.msg.size < *n as u64,
        SearchKey::Uid(spec) => spec
            .split(',')
            .filter_map(|p| super::query::bounds(p, highest_uid))
            .any(|range| range.contains(&v.msg.uid)),
        SearchKey::Or(a, b) => {
            matches_in_mailbox(a, v, highest_uid) || matches_in_mailbox(b, v, highest_uid)
        }
        SearchKey::Not(k) => !matches_in_mailbox(k, v, highest_uid),
        SearchKey::And(ks) => ks.iter().all(|k| matches_in_mailbox(k, v, highest_uid)),
    }
}

/// Whether any of `keys` looks inside the message.
pub fn reads_content(keys: &[SearchKey]) -> bool {
    keys.iter().any(reads)
}

fn reads(key: &SearchKey) -> bool {
    match key {
        SearchKey::From(_)
        | SearchKey::To(_)
        | SearchKey::Subject(_)
        | SearchKey::SentSince(_)
        | SearchKey::SentBefore(_)
        | SearchKey::SentOn(_)
        | SearchKey::Header(..)
        | SearchKey::Text(_)
        | SearchKey::Body(_) => true,
        SearchKey::Or(a, b) => reads(a) || reads(b),
        SearchKey::Not(k) => reads(k),
        SearchKey::And(ks) => reads_content(ks),
        _ => false,
    }
}

/// One RFC 5256 sort criterion.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SortCrit {
    /// Internal (arrival) date.
    Arrival,
    /// Sent time from the Date header, falling back to arrival time.
    Date,
    /// Subject header, case-folded, `Re:`-stripped.
    Subject,
    /// From header, case-folded.
    From,
    /// First Cc mailbox.
    Cc,
    /// To header, case-folded.
    To,
    /// Message size.
    Size,
}

impl SortCrit {
    pub(super) fn parse(token: &str) -> Option<Self> {
        match token.to_ascii_uppercase().as_str() {
            "ARRIVAL" => Some(Self::Arrival),
            "DATE" => Some(Self::Date),
            "SUBJECT" => Some(Self::Subject),
            "FROM" => Some(Self::From),
            "CC" => Some(Self::Cc),
            "TO" => Some(Self::To),
            "SIZE" => Some(Self::Size),
            _ => None,
        }
    }
}

/// Parse `REVERSE DATE SUBJECT` → (reversed?, criteria list).
pub fn parse_sort_criteria(s: &str) -> (bool, Vec<SortCrit>) {
    let mut reverse = false;
    let mut crits = Vec::new();
    for tok in s.split_whitespace() {
        if tok.eq_ignore_ascii_case("REVERSE") {
            reverse = true;
        } else if let Some(criterion) = SortCrit::parse(tok) {
            crits.push(criterion);
        }
    }
    if crits.is_empty() {
        crits.push(SortCrit::Arrival);
    }
    (reverse, crits)
}

fn base_subject(s: &str) -> String {
    let mut t = s.trim();
    loop {
        let lower = t.to_ascii_lowercase();
        if lower.starts_with("re:") || lower.starts_with("fw:") {
            t = t[3..].trim_start();
        } else if lower.starts_with("fwd:") {
            t = t[4..].trim_start();
        } else {
            break;
        }
    }
    t.to_lowercase()
}

/// Whether ordering by `crits` reads headers.
pub fn sorts_on_headers(crits: &[SortCrit]) -> bool {
    crits.iter().any(|c| {
        matches!(
            c,
            SortCrit::Date | SortCrit::Subject | SortCrit::From | SortCrit::To | SortCrit::Cc
        )
    })
}

#[derive(PartialEq, Eq, PartialOrd, Ord)]
pub(super) enum SortValue {
    Date(i64),
    Size(u64),
    Header(String),
}

/// Keep only the requested fields after matching.
pub(super) fn sort_key<K>(view: &MsgView<'_, K>, crits: &[SortCrit]) -> Vec<SortValue> {
    crits
        .iter()
        .map(|c| match c {
            SortCrit::Arrival => SortValue::Date(view.msg.internal_date),
            SortCrit::Date => SortValue::Date(
                view.sent_date()
                    .map_or(view.msg.internal_date, |d| d.timestamp()),
            ),
            SortCrit::Size => SortValue::Size(view.msg.size),
            SortCrit::Subject => {
                SortValue::Header(base_subject(&view.header("Subject").unwrap_or_default()))
            }
            SortCrit::From => mailbox_key(view, "From"),
            SortCrit::Cc => mailbox_key(view, "Cc"),
            SortCrit::To => mailbox_key(view, "To"),
        })
        .collect()
}

fn mailbox_key<K>(view: &MsgView<'_, K>, name: &str) -> SortValue {
    let header = view.header(name).unwrap_or_default();
    let first = mailrs_rfc5322::split_list(&header)
        .next()
        .unwrap_or_default();
    let spec = mailrs_rfc5322::addr_spec(first);
    let mailbox = spec
        .rsplit_once('@')
        .map(|(local, _)| local)
        .unwrap_or_default();
    SortValue::Header(mailbox.trim_matches('"').to_lowercase())
}

/// Sort filtered messages per criteria; ties fall back to uid order.
pub fn sort<'a, K>(
    mut msgs: Vec<MsgView<'a, K>>,
    reverse: bool,
    crits: &[SortCrit],
) -> Vec<MsgView<'a, K>> {
    msgs.sort_by_cached_key(|view| (sort_key(view, crits), view.msg.uid));
    if reverse {
        msgs.reverse();
    }
    msgs
}

#[cfg(test)]
mod tests {
    use super::*;

    fn msg(uid: u32, date: i64, size: u64) -> Message<()> {
        Message {
            uid,
            seqno: uid,
            flags: vec![],
            internal_date: date,
            size,
            modseq: 1,
            key: (),
        }
    }

    #[test]
    fn search_all_header_occurrences_up_to_body_separator() {
        let padding = format!("X-Pad: {}\r\n", "x".repeat(750)).repeat(24);
        let raw = format!(
            "Received: first\r\n{padding}Received: second\r\n\tby relay\r\nSubject: =?utf-8?Q?Livraison_?=\r\n =?utf-8?Q?confirm=C3=A9e?=\r\nX-Empty:\r\n\r\nX-Body: hidden"
        );
        let message = msg(1, 0, raw.len() as u64);
        let view = MsgView::new(&message, raw.as_bytes());
        for (field, text, expected) in [
            ("received", "second by RELAY", true),
            ("Received", "first second", false),
            ("Subject", "livraison confirmée", true),
            ("X-Empty", "", true),
            ("X-Body", "", false),
        ] {
            assert_eq!(
                matches(&SearchKey::Header(field.into(), text.into()), &view),
                expected,
                "{field} {text}"
            );
        }
        assert_eq!(view.header("Received").as_deref(), Some("first"));
    }

    #[test]
    fn uid_set_membership() {
        let low = msg(5, 1000, 40);
        let high = msg(9, 1001, 41);
        for (spec, expected) in [
            ("*", vec![9]),
            ("*:*", vec![9]),
            ("12:*", vec![9]),
            ("*:7", vec![9]),
            ("9:5,9", vec![5, 9]),
            ("6:8", vec![]),
        ] {
            let key = SearchKey::Uid(spec.into());
            let found: Vec<_> = [&low, &high]
                .into_iter()
                .filter(|m| matches_in_mailbox(&key, &MsgView::new(m, b""), 9))
                .map(|m| m.uid)
                .collect();
            assert_eq!(found, expected, "{spec}");
        }
    }

    #[test]
    fn or_not_and_evaluation() {
        let raw = b"From: alice@x.y\r\nSubject: hello world\r\n\r\nbody text";
        let m = msg(1, 1000, 40);
        let v = MsgView::new(&m, raw);
        use SearchKey::*;
        assert!(matches(
            &Or(Box::new(From("bob".into())), Box::new(From("alice".into()))),
            &v
        ));
        assert!(matches(&Not(Box::new(From("bob".into()))), &v));
        assert!(matches(
            &And(vec![Subject("hello".into()), Text("body".into())]),
            &v
        ));
        assert!(!matches(
            &And(vec![Subject("hello".into()), Text("nope".into())]),
            &v
        ));
        assert!(matches(&Header("Subject".into(), "world".into()), &v));
        assert!(matches(&Larger(10), &v));
        assert!(!matches(&Smaller(10), &v));
    }

    #[test]
    fn only_keys_on_the_content_read_it() {
        use SearchKey::*;
        assert!(!reads_content(&[Seen, Uid("1:*".into()), Larger(3)]));
        assert!(reads_content(&[Not(Box::new(Or(
            Box::new(Seen),
            Box::new(Body("x".into()))
        )))]));
    }

    #[test]
    fn sort_by_subject_strips_re_prefix() {
        let (m1, m2) = (msg(1, 10, 1), msg(2, 20, 1));
        let views = vec![
            MsgView::new(&m1, b"Subject: Re: banana\r\n\r\n."),
            MsgView::new(&m2, b"Subject: apple\r\n\r\n."),
        ];
        let sorted = sort(views, false, &[SortCrit::Subject]);
        assert_eq!(sorted[0].msg().uid, 2, "apple before (Re:) banana");
        let (rev, crits) = parse_sort_criteria("REVERSE SUBJECT");
        assert!(rev);
        assert_eq!(crits, vec![SortCrit::Subject]);
    }
}
