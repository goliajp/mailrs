//! The account holder (口座名義) written with a transfer destination.
//!
//! A payment service that issues one account per order (楽天銀行's
//! 法人第N支店 accounts are the common case) gives every order a new number
//! at the same bank under the same holder. Keyed by bank and holder, those
//! numbers read as one payee; a payee asking to be paid at another bank,
//! or under another name, still reads as a new one.
//!
//! The holder is read after a label (`口座名義`, `名義人`, `受取人` …), on
//! the label's line or, when the label ends its line as a flattened table
//! cell does, on the next one. The label is looked for in the account's
//! window counted in written lines and characters, not raw ones: an HTML
//! table flattened to text puts a line break at every cell and keeps the
//! source's indentation, which would push the next row out of reach.
//!
//! Without a label, the holder is what follows the number, on its line or
//! the next line holding text, when that is written the way a bank writes
//! a holder: in katakana (`カ）ゴリア`, `アナザ－レ－ン（カ`), with Latin
//! letters and the brackets of a company's abbreviation at most.
//!
//! Written forms of one name are made to key alike: full- and half-width,
//! spaces, small kana and the several dashes a long vowel is typed with.
//! Folding small kana costs something: two holders that differ only by a
//! small kana (`キツタ` and `キッタ`) at one bank key alike, so a sender
//! moving payment from one to the other is not read as a change. Bank
//! systems write holders with large kana anyway, so such a pair is rare.

use super::super::banks::{fold_kana, fold_width};
use super::scan::{nearest, occurrences, skip_separators};
use super::{CHARS_AFTER, CHARS_BEFORE, LINES_AFTER, LINES_BEFORE};

/// Longest first, so `口座名義人` is not read as `口座名義` and a `人`.
const LABELS: [&str; 6] = [
    "口座名義人",
    "口座名義",
    "受取人名",
    "名義人",
    "受取人",
    "名義",
];

/// What starts the line after an empty holder cell.
const NOT_NAMES: [&str; 8] = [
    "口座",
    "銀行",
    "支店",
    "金融機関",
    "預金",
    "種別",
    "番号",
    "振込",
];

/// The longest holder read, in characters.
const HOLDER_MAX: usize = 32;

/// The holder of the account written at `start..end`, normalised; `None`
/// without a label followed by something that can be a name, or a kana
/// name right after the number.
pub(super) fn find(chars: &[char], start: usize, end: usize) -> Option<String> {
    let lo = reach(chars, start, LINES_BEFORE, CHARS_BEFORE, false);
    let hi = reach(chars, end, LINES_AFTER, CHARS_AFTER, true);
    let at = start;
    let mut found = Vec::new();
    for label in LABELS {
        for p in occurrences(chars, lo, hi, label) {
            let taken = found.iter().any(|(q, _): &(usize, String)| *q == p);
            if taken || covered(&found, p) {
                continue;
            }
            if let Some(name) = value_after(chars, p + label.chars().count()) {
                found.push((p, name));
            }
        }
    }
    nearest(found, at).or_else(|| unlabeled(chars, end))
}

/// The kana name right after the number: on its line, else on the next
/// line holding text.
fn unlabeled(chars: &[char], end: usize) -> Option<String> {
    let line_end = |from: usize| {
        (from..chars.len())
            .find(|&k| chars[k] == '\n')
            .unwrap_or(chars.len())
    };
    let mut i = skip_separators(chars, end, chars.len());
    let mut e = line_end(i);
    if chars[i..e].iter().all(|c| c.is_whitespace()) {
        i = (e..chars.len()).find(|&k| !chars[k].is_whitespace())?;
        e = line_end(i);
    }
    let raw: String = chars[i..e.min(i + HOLDER_MAX)].iter().collect();
    let name = normalize(&raw);
    kana_name(&name).then_some(name)
}

/// Katakana, with Latin letters and a company abbreviation's brackets at
/// most; two katakana at least.
fn kana_name(name: &str) -> bool {
    let kana = name
        .chars()
        .filter(|c| ('\u{30A1}'..='\u{30FC}').contains(c))
        .count();
    kana >= 2
        && name.chars().all(|c| {
            ('\u{30A1}'..='\u{30FC}').contains(&c)
                || c.is_ascii_uppercase()
                || matches!(c, '(' | ')' | '.' | ',' | '・' | '/')
        })
}

/// A shorter label inside a longer one already read (`名義` in `口座名義`).
fn covered(found: &[(usize, String)], p: usize) -> bool {
    found.iter().any(|(q, _)| *q < p && p < q + 5)
}

/// How far from `from` the label may be: `lines` lines holding text and
/// `written` characters other than white space, backward or `forward`.
fn reach(chars: &[char], from: usize, lines: usize, written: usize, forward: bool) -> usize {
    let (mut i, mut seen, mut line_seen, mut text_on_line) = (from, 0, 0, false);
    loop {
        let next = match forward {
            true => chars.get(i).copied(),
            false => i.checked_sub(1).map(|k| chars[k]),
        };
        let Some(c) = next else { return i };
        if c == '\n' {
            if text_on_line {
                if line_seen == lines {
                    return i;
                }
                line_seen += 1;
            }
            text_on_line = false;
        } else if !c.is_whitespace() {
            if seen == written {
                return i;
            }
            seen += 1;
            text_on_line = true;
        }
        i = match forward {
            true => i + 1,
            false => i - 1,
        };
    }
}

fn value_after(chars: &[char], from: usize) -> Option<String> {
    let hi = chars.len();
    let mut i = skip_separators(chars, from, hi);
    // a label ending its cell: the value is in the next cell
    if chars[i..hi]
        .iter()
        .take_while(|c| c.is_whitespace())
        .any(|c| *c == '\n')
    {
        while i < hi && chars[i].is_whitespace() {
            i += 1;
        }
    }
    let end = (i..hi.min(i + HOLDER_MAX))
        .find(|&k| chars[k] == '\n')
        .unwrap_or_else(|| hi.min(i + HOLDER_MAX));
    let raw: String = chars.get(i..end)?.iter().collect();
    // an empty cell: the next line is the table's next label, not a name
    if NOT_NAMES.iter().any(|l| raw.starts_with(l)) {
        return None;
    }
    let name = normalize(&raw);
    let named = name
        .chars()
        .filter(|c| c.is_alphabetic() || ('\u{30A0}'..='\u{30FF}').contains(c))
        .count();
    (named >= 2).then_some(name)
}

/// One written form of a holder's name: half-width kana and full-width
/// ASCII folded, spaces gone, small kana as large, every dash as `ー`,
/// letters upper case.
pub(crate) fn normalize(name: &str) -> String {
    fold_kana(name)
        .chars()
        .map(fold_width)
        .filter(|c| !c.is_whitespace())
        .map(large_kana)
        .map(|c| match c {
            '-' | '\u{2010}' | '\u{2011}' | '\u{2012}' | '\u{2013}' | '\u{2014}' | '\u{2015}'
            | '\u{2212}' | '\u{30FC}' => 'ー',
            _ => c.to_ascii_uppercase(),
        })
        .collect()
}

fn large_kana(c: char) -> char {
    const SMALL: &str = "ァィゥェォッャュョヮヵヶぁぃぅぇぉっゃゅょゎ";
    const LARGE: &str = "アイウエオツヤユヨワカケあいうえおつやゆよわ";
    match SMALL.chars().position(|s| s == c) {
        Some(i) => LARGE.chars().nth(i).unwrap_or(c),
        None => c,
    }
}
