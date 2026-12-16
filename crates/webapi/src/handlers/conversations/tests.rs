use super::extract_cc_header;
use crate::handlers::conversation_body::extract_header;

#[test]
fn returns_none_when_no_cc_header() {
    let m = b"From: a@x\r\nTo: b@x\r\nSubject: hi\r\n\r\nbody";
    assert_eq!(extract_cc_header(m), None);
}

#[test]
fn extracts_single_line_cc() {
    let m = b"From: a@x\r\nTo: b@x\r\nCc: c@x, d@x\r\nSubject: hi\r\n\r\nbody";
    assert_eq!(extract_cc_header(m).as_deref(), Some("c@x, d@x"));
}

#[test]
fn extracts_folded_cc() {
    let m = b"From: a@x\r\nCc: c@x,\r\n d@x,\r\n\te@x\r\nSubject: hi\r\n\r\nbody";
    assert_eq!(extract_cc_header(m).as_deref(), Some("c@x, d@x, e@x"));
}

#[test]
fn case_insensitive_header_name() {
    let m = b"From: a@x\r\nCC: c@x\r\n\r\nbody";
    assert_eq!(extract_cc_header(m).as_deref(), Some("c@x"));
}

#[test]
fn stops_at_header_terminator() {
    let m = b"From: a@x\r\n\r\nCc: fake@x\r\nbody";
    assert_eq!(extract_cc_header(m), None);
}

#[test]
fn empty_cc_returns_none() {
    let m = b"From: a@x\r\nCc:   \r\n\r\nbody";
    assert_eq!(extract_cc_header(m), None);
}

/// The two headers differ by a suffix, and the prefix match has to
/// include the colon or every message would report its `-Post`
/// value as the target list.
#[test]
fn list_unsubscribe_does_not_match_list_unsubscribe_post() {
    let m = b"From: a@x\r\nList-Unsubscribe-Post: List-Unsubscribe=One-Click\r\n\
              List-Unsubscribe: <https://e.example/u>\r\n\r\nbody";
    assert_eq!(
        extract_header(m, b"list-unsubscribe:").as_deref(),
        Some("<https://e.example/u>")
    );
    assert_eq!(
        extract_header(m, b"list-unsubscribe-post:").as_deref(),
        Some("List-Unsubscribe=One-Click")
    );
}

/// Unfolding leaves the fold's space behind, which is what
/// `mailrs_clean::parse_unsubscribe` then takes back out of a web
/// target. The two halves have to agree or long links stay broken.
#[test]
fn a_folded_unsubscribe_header_arrives_as_one_value_with_the_fold_space() {
    let m =
        b"From: a@x\r\nList-Unsubscribe: <https://e.example/optin/4bda\r\n f716929>\r\n\r\nbody";
    let raw = extract_header(m, b"list-unsubscribe:").expect("header");
    assert_eq!(raw, "<https://e.example/optin/4bda f716929>");
    let parsed = mailrs_clean::parse_unsubscribe(&raw, None).expect("target");
    assert_eq!(parsed.http, vec!["https://e.example/optin/4bdaf716929"]);
}
