//! Character-level scanning shared by the account recognisers: the window
//! around a number, runs of digits and name characters, and matching.

use super::{CHARS_AFTER, CHARS_BEFORE, LINES_AFTER, LINES_BEFORE, SEPARATORS};

/// The span the parts of an account at `start..end` may be found in.
pub(super) fn window(chars: &[char], start: usize, end: usize) -> (usize, usize) {
    let mut lo = start;
    let mut lines = 0;
    while lo > 0 && start - lo < CHARS_BEFORE {
        if chars[lo - 1] == '\n' {
            if lines == LINES_BEFORE {
                break;
            }
            lines += 1;
        }
        lo -= 1;
    }
    let mut hi = end;
    let mut lines = 0;
    while hi < chars.len() && hi - end < CHARS_AFTER {
        if chars[hi] == '\n' {
            if lines == LINES_AFTER {
                break;
            }
            lines += 1;
        }
        hi += 1;
    }
    (lo, hi)
}

pub(super) fn is_name_char(c: char) -> bool {
    matches!(c,
        '\u{3040}'..='\u{30FF}' | '\u{4E00}'..='\u{9FFF}' | '\u{3005}' | '\u{FF66}'..='\u{FF9F}'
        | 'A'..='Z' | 'a'..='z' | '&')
}

pub(super) fn name_char_at(chars: &[char], i: usize) -> bool {
    chars.get(i).is_some_and(|&c| is_name_char(c))
}

pub(super) fn nearest(found: Vec<(usize, String)>, at: usize) -> Option<String> {
    found
        .into_iter()
        .min_by_key(|(p, _)| p.abs_diff(at))
        .map(|(_, s)| s)
}

pub(super) fn skip_separators(chars: &[char], mut i: usize, hi: usize) -> usize {
    while i < hi && SEPARATORS.contains(chars[i]) {
        i += 1;
    }
    i
}

/// The digits starting at `i`, when their count is in `len` and no digit
/// follows.
pub(super) fn digits_at(
    chars: &[char],
    i: usize,
    len: std::ops::RangeInclusive<usize>,
) -> Option<String> {
    let n = chars
        .get(i..)?
        .iter()
        .take_while(|c| c.is_ascii_digit())
        .count();
    len.contains(&n).then(|| chars[i..i + n].iter().collect())
}

/// Every run of ASCII digits, as `(start, len)`.
pub(super) fn digit_runs(chars: &[char]) -> Vec<(usize, usize)> {
    let mut out = Vec::new();
    let mut i = 0;
    while i < chars.len() {
        let n = chars[i..].iter().take_while(|c| c.is_ascii_digit()).count();
        if n > 0 {
            out.push((i, n));
        }
        i += n.max(1);
    }
    out
}

/// A run not part of a phone number, a postcode, a decimal or a grouped
/// amount.
pub(super) fn standalone(chars: &[char], at: usize, len: usize) -> bool {
    let before = at.checked_sub(1).map(|i| chars[i]);
    let after = chars.get(at + len).copied();
    !matches!(before, Some('-' | '〒' | '.' | ',' | '+')) && !matches!(after, Some('-' | '.' | ','))
}

pub(super) fn starts(chars: &[char], i: usize, pat: &str) -> bool {
    let mut rest = chars.get(i..).unwrap_or(&[]).iter();
    pat.chars().all(|p| rest.next() == Some(&p))
}

pub(super) fn ends_at(chars: &[char], end: usize, pat: &str) -> bool {
    let n = pat.chars().count();
    end >= n && starts(chars, end - n, pat)
}

/// Where `pat` starts, wholly inside `lo..hi`.
pub(super) fn occurrences<'a>(
    chars: &'a [char],
    lo: usize,
    hi: usize,
    pat: &'a str,
) -> impl Iterator<Item = usize> + 'a {
    let n = pat.chars().count();
    (lo..hi.saturating_sub(n.saturating_sub(1))).filter(move |&i| starts(chars, i, pat))
}
