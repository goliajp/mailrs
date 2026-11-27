//! STARTTLS on 143, implicit TLS on 993, and 143 without a certificate,
//! over real sockets and a real handshake.

use base64::Engine;

use crate::test_support::{Client, PASSWORD, USER, cert, directory, listener};

fn plain(user: &str, pass: &str) -> String {
    base64::engine::general_purpose::STANDARD.encode(format!("\0{user}\0{pass}"))
}

fn tagged(reply: &str) -> &str {
    reply.lines().last().unwrap_or("")
}

#[tokio::test]
async fn starttls_is_required_before_login_and_resets_the_capabilities() {
    let cert = cert();
    let (l, addr) = listener().await;
    tokio::spawn(super::serve_plain(
        l,
        directory(),
        Some(cert.server.clone()),
    ));

    let mut c = Client::connect(addr).await;
    let greeting = c.line().await;
    assert!(greeting.contains(" STARTTLS "), "{greeting}");
    assert!(greeting.contains(" LOGINDISABLED "), "{greeting}");
    assert!(!greeting.contains("AUTH="), "{greeting}");

    c.send("a1 CAPABILITY\r\n").await;
    let r = c.until("a1 ").await;
    assert!(r.contains(" STARTTLS LOGINDISABLED "), "{r}");
    assert!(!r.contains("AUTH="), "{r}");

    c.send(&format!("a2 LOGIN {USER} \"{PASSWORD}\"\r\n")).await;
    let r = c.until("a2 ").await;
    assert!(tagged(&r).starts_with("a2 NO [PRIVACYREQUIRED]"), "{r}");
    c.send(&format!(
        "a3 AUTHENTICATE PLAIN {}\r\n",
        plain(USER, PASSWORD)
    ))
    .await;
    let r = c.until("a3 ").await;
    assert!(tagged(&r).starts_with("a3 NO [PRIVACYREQUIRED]"), "{r}");
    c.send("a4 SELECT INBOX\r\n").await;
    let r = c.until("a4 ").await;
    assert!(tagged(&r).starts_with("a4 NO "), "{r}");

    // a command pipelined behind STARTTLS was sent in clear and must not run
    c.send("a5 STARTTLS\r\na6 NOOP\r\n").await;
    let r = c.until("a5 ").await;
    assert!(tagged(&r).starts_with("a5 OK "), "{r}");
    let mut c = c.upgrade(&cert).await;

    c.send("b1 NOOP\r\n").await;
    let r = c.line().await;
    assert!(r.starts_with("b1 OK "), "pipelined plaintext answered: {r}");
    c.send("b2 CAPABILITY\r\n").await;
    let r = c.until("b2 ").await;
    assert!(r.contains(" AUTH=PLAIN "), "{r}");
    assert!(!r.contains("STARTTLS"), "{r}");
    assert!(!r.contains("LOGINDISABLED"), "{r}");
    c.send("b3 STARTTLS\r\n").await;
    let r = c.until("b3 ").await;
    assert!(tagged(&r).starts_with("b3 BAD "), "{r}");
    c.send(&format!("b4 LOGIN {USER} wrong\r\n")).await;
    let r = c.until("b4 ").await;
    assert!(tagged(&r).starts_with("b4 NO "), "{r}");
    c.send(&format!("b5 LOGIN {USER} \"{PASSWORD}\"\r\n")).await;
    let r = c.until("b5 ").await;
    assert!(tagged(&r).starts_with("b5 OK "), "{r}");
}

#[tokio::test]
async fn implicit_tls_offers_no_starttls_and_takes_authenticate_plain() {
    let cert = cert();
    let (l, addr) = listener().await;
    tokio::spawn(super::serve_tls(l, directory(), cert.server.clone()));

    let mut c = Client::connect_tls(addr, &cert).await;
    let greeting = c.line().await;
    assert!(greeting.contains(" AUTH=PLAIN "), "{greeting}");
    assert!(!greeting.contains("STARTTLS"), "{greeting}");
    assert!(!greeting.contains("LOGINDISABLED"), "{greeting}");

    c.send("a1 STARTTLS\r\n").await;
    let r = c.until("a1 ").await;
    assert!(tagged(&r).starts_with("a1 BAD "), "{r}");

    c.send(&format!(
        "a2 AUTHENTICATE PLAIN {}\r\n",
        plain(USER, "wrong")
    ))
    .await;
    let r = c.until("a2 ").await;
    assert!(tagged(&r).starts_with("a2 NO "), "{r}");

    // without an initial response the server asks for it
    c.send("a3 AUTHENTICATE PLAIN\r\n").await;
    let r = c.line().await;
    assert!(r.starts_with("+"), "{r}");
    c.send(&format!("{}\r\n", plain(USER, PASSWORD))).await;
    let r = c.until("a3 ").await;
    assert!(tagged(&r).starts_with("a3 OK "), "{r}");
    c.send("a4 SELECT INBOX\r\n").await;
    let r = c.until("a4 ").await;
    assert!(tagged(&r).starts_with("a4 OK "), "{r}");
}

#[tokio::test]
async fn without_a_certificate_143_takes_logins_in_clear() {
    let (l, addr) = listener().await;
    tokio::spawn(super::serve_plain(l, directory(), None));

    let mut c = Client::connect(addr).await;
    let greeting = c.line().await;
    assert!(greeting.contains(" AUTH=PLAIN "), "{greeting}");
    assert!(!greeting.contains("STARTTLS"), "{greeting}");
    c.send("a1 STARTTLS\r\n").await;
    let r = c.until("a1 ").await;
    assert!(tagged(&r).starts_with("a1 BAD "), "{r}");
    c.send(&format!("a2 LOGIN {USER} \"{PASSWORD}\"\r\n")).await;
    let r = c.until("a2 ").await;
    assert!(tagged(&r).starts_with("a2 OK "), "{r}");

    c.send("root LIST \"\" \"\"\r\n").await;
    let r = c.until("root ").await;
    assert_eq!(r.lines().next(), Some("* LIST (\\Noselect) \"/\" \"\""));
    assert_eq!(r.lines().count(), 2, "{r}");
    assert!(tagged(&r).starts_with("root OK"), "{r}");

    for verb in ["LIST", "LSUB"] {
        c.send(&format!("scope {verb} Missing/ %\r\n")).await;
        let r = c.until("scope ").await;
        assert_eq!(r.lines().count(), 1, "{r}");
        assert!(tagged(&r).starts_with("scope OK"), "{r}");
    }

    // every advertised verb answers: NAMESPACE was listed long before it was
    assert!(greeting.contains(" NAMESPACE "), "{greeting}");
    c.send("a3 NAMESPACE\r\n").await;
    let r = c.until("a3 ").await;
    assert!(r.contains("* NAMESPACE ((\"\" \"/\")) NIL NIL"), "{r}");
    assert!(tagged(&r).starts_with("a3 OK "), "{r}");
}

#[tokio::test]
async fn sent_search_uses_local_days_and_sort_uses_absolute_times() {
    let mail = directory();
    mail.deliver("Date: Wed, 31 Dec 1969 23:30:00 -0500\r\n\r\nold");
    mail.deliver(&format!(
        "{}Date: Fri, 2 Jan 1970\r\n 00:30:00 +0900\r\n\r\nnew",
        "Received: from relay.example.test\r\n".repeat(512)
    ));
    mail.deliver("Subject: undated\r\n\r\nno date");
    let (listener, addr) = listener().await;
    tokio::spawn(super::serve_plain(listener, mail, None));
    let mut client = Client::connect(addr).await;
    client.line().await;
    client
        .send(&format!("a LOGIN {USER} \"{PASSWORD}\"\r\n"))
        .await;
    assert!(tagged(&client.until("a ").await).starts_with("a OK"));
    client.send("b EXAMINE INBOX\r\n").await;
    assert!(tagged(&client.until("b ").await).starts_with("b OK"));
    for (criteria, expected) in [
        ("ON 1-Jan-1970", "* SEARCH 1 2 3"),
        ("SENTON 1-Jan-1970", "* SEARCH"),
        ("SENTON \"31-Dec-1969\"", "* SEARCH 1"),
        ("SENTBEFORE 1-Jan-1970", "* SEARCH 1"),
        ("SENTSINCE 2-Jan-1970", "* SEARCH 2"),
    ] {
        client.send(&format!("s UID SEARCH {criteria}\r\n")).await;
        let reply = client.until("s ").await;
        assert!(tagged(&reply).starts_with("s OK"), "{reply}");
        assert_eq!(
            reply.lines().find(|line| line.starts_with("* SEARCH")),
            Some(expected),
            "{criteria}"
        );
    }
    for (criterion, expected) in [
        ("ARRIVAL", "* SORT 1 2 3"),
        ("DATE", "* SORT 3 1 2"),
        ("REVERSE DATE", "* SORT 2 1 3"),
    ] {
        client
            .send(&format!("s UID SORT ({criterion}) UTF-8 ALL\r\n"))
            .await;
        let reply = client.until("s ").await;
        assert!(tagged(&reply).starts_with("s OK"), "{reply}");
        assert_eq!(
            reply.lines().find(|line| line.starts_with("* SORT")),
            Some(expected),
            "{criterion}"
        );
    }
}

#[tokio::test]
async fn recipient_search_uses_only_the_requested_address_field() {
    let mail = directory();
    for field in ["To", "Cc", "Bcc"] {
        mail.deliver(&format!("{field}: Team <team@example.org>\r\n\r\nhello"));
    }
    let (listener, addr) = listener().await;
    tokio::spawn(super::serve_plain(listener, mail, None));
    let mut client = Client::connect(addr).await;
    client.line().await;
    client
        .send(&format!("a LOGIN {USER} \"{PASSWORD}\"\r\n"))
        .await;
    assert!(tagged(&client.until("a ").await).starts_with("a OK"));
    client.send("b EXAMINE INBOX\r\n").await;
    assert!(tagged(&client.until("b ").await).starts_with("b OK"));
    for (criteria, expected) in [
        ("TO team@example.org", "* SEARCH 1"),
        ("CC team@example.org", "* SEARCH 2"),
        ("BCC team@example.org", "* SEARCH 3"),
        ("OR TO team@example.org CC team@example.org", "* SEARCH 1 2"),
    ] {
        client.send(&format!("s UID SEARCH {criteria}\r\n")).await;
        let reply = client.until("s ").await;
        assert!(tagged(&reply).starts_with("s OK"), "{reply}");
        assert_eq!(
            reply.lines().find(|line| line.starts_with("* SEARCH")),
            Some(expected),
            "{criteria}"
        );
    }
}

#[tokio::test]
async fn sequence_sets_use_the_selected_mailbox_and_return_each_message_once() {
    let mail = directory();
    for subject in ["first", "second", "third"] {
        mail.deliver(&format!("Subject: {subject}\r\n\r\nhello"));
    }
    let (l, addr) = listener().await;
    tokio::spawn(super::serve_plain(l, mail, None));
    let mut c = Client::connect(addr).await;
    c.line().await;
    c.send(&format!("a LOGIN {USER} \"{PASSWORD}\"\r\n")).await;
    assert!(tagged(&c.until("a ").await).starts_with("a OK"));
    c.send("b EXAMINE INBOX\r\n").await;
    assert!(tagged(&c.until("b ").await).starts_with("b OK"));
    for (command, lines) in [
        ("UID SEARCH UID *", vec!["* SEARCH 3"]),
        ("UID SEARCH UID 999:*", vec!["* SEARCH 3"]),
        ("UID SEARCH SUBJECT first UID *", vec!["* SEARCH"]),
        ("UID SORT (ARRIVAL) UTF-8 UID *", vec!["* SORT 3"]),
        (
            "UID FETCH 3:2,2:* (UID)",
            vec!["* 2 FETCH (UID 2)", "* 3 FETCH (UID 3)"],
        ),
        (
            "FETCH *:2,3 (UID)",
            vec!["* 2 FETCH (UID 2)", "* 3 FETCH (UID 3)"],
        ),
    ] {
        c.send(&format!("s {command}\r\n")).await;
        let reply = c.until("s ").await;
        assert!(tagged(&reply).starts_with("s OK"), "{command}: {reply}");
        let data: Vec<_> = reply.lines().filter(|line| line.starts_with('*')).collect();
        assert_eq!(data, lines, "{command}");
    }
}

#[tokio::test]
async fn search_and_sort_mail_with_large_attachments() {
    let mail = directory();
    let attachment = "YWFh".repeat(256 * 1024);
    for uid in 1..=24 {
        let subject = 25 - uid;
        mail.deliver(&format!(
            "Subject: {subject:02}\r\nContent-Type: application/octet-stream\r\nContent-Transfer-Encoding: base64\r\n\r\n{attachment}"
        ));
    }
    let (l, addr) = listener().await;
    tokio::spawn(super::serve_plain(l, mail, None));
    let mut c = Client::connect(addr).await;
    c.line().await;
    c.send(&format!("a LOGIN {USER} \"{PASSWORD}\"\r\n")).await;
    assert!(tagged(&c.until("a ").await).starts_with("a OK"));
    c.send("b EXAMINE INBOX\r\n").await;
    assert!(tagged(&c.until("b ").await).starts_with("b OK"));
    for (command, expected) in [
        ("UID SEARCH BODY YWFh UID 22:*", "* SEARCH 22 23 24"),
        (
            "UID SORT (SUBJECT) UTF-8 BODY YWFh UID 22:*",
            "* SORT 24 23 22",
        ),
        ("SORT (SIZE SUBJECT) UTF-8 UID 22:*", "* SORT 24 23 22"),
    ] {
        c.send(&format!("s {command}\r\n")).await;
        let reply = c.until("s ").await;
        assert_eq!(reply.lines().next(), Some(expected));
        assert!(tagged(&reply).starts_with("s OK"), "{reply}");
    }
}

#[tokio::test]
async fn sort_reverses_only_the_following_key_and_keeps_mailbox_ties() {
    let mail = directory();
    for (subject, cc) in [
        ("Beta", "Zed <alpha@one.test>"),
        ("Beta", "Alpha <zed@one.test>"),
        ("Alpha", "Beta <zed@two.test>"),
        ("Beta", "Zed <alpha@one.test>"),
    ] {
        mail.deliver(&format!("Subject: {subject}\r\nCc: {cc}\r\n\r\nbody"));
    }
    let (l, addr) = listener().await;
    tokio::spawn(super::serve_plain(l, mail, None));
    let mut c = Client::connect(addr).await;
    c.line().await;
    c.send(&format!("a LOGIN {USER} \"{PASSWORD}\"\r\n")).await;
    assert!(tagged(&c.until("a ").await).starts_with("a OK"));
    c.send("b EXAMINE INBOX\r\n").await;
    assert!(tagged(&c.until("b ").await).starts_with("b OK"));
    for (criteria, sequence) in [
        ("REVERSE SUBJECT CC", "1 4 2 3"),
        ("SUBJECT REVERSE CC", "3 2 1 4"),
        ("REVERSE SUBJECT REVERSE CC", "2 1 4 3"),
        ("REVERSE ARRIVAL", "1 2 3 4"),
        ("CC", "1 4 2 3"),
    ] {
        c.send(&format!("s UID SORT ({criteria}) UTF-8 ALL\r\n"))
            .await;
        let r = c.until("s ").await;
        assert_eq!(
            r.lines().next(),
            Some(format!("* SORT {sequence}").as_str())
        );
        assert!(tagged(&r).starts_with("s OK"), "{r}");
    }
    for criteria in ["REVERSE", "REVERSE REVERSE DATE", "BOGUS", ""] {
        c.send(&format!("s SORT ({criteria}) UTF-8 ALL\r\n")).await;
        assert!(tagged(&c.until("s ").await).starts_with("s BAD"));
    }
}

#[tokio::test]
async fn malformed_command_completes_its_tag_before_the_next_command() {
    let (listener, addr) = listener().await;
    tokio::spawn(super::serve_plain(listener, directory(), None));
    let mut c = Client::connect(addr).await;
    c.line().await;
    c.send("a STATUS \"unfinished\r\nb NOOP\r\n").await;
    assert!(c.line().await.starts_with("a BAD "));
    assert!(c.line().await.starts_with("b OK "));
    c.send("+ NOOP\r\n").await;
    assert!(c.line().await.starts_with("* BAD "));
}

#[tokio::test]
async fn quoted_folder_suffix_cannot_select_a_different_mailbox() {
    let (listener, addr) = listener().await;
    tokio::spawn(super::serve_plain(listener, directory(), None));
    let mut c = Client::connect(addr).await;
    c.line().await;
    c.send(&format!("a LOGIN {USER} \"{PASSWORD}\"\r\n")).await;
    assert!(tagged(&c.until("a ").await).starts_with("a OK"));
    for verb in ["SELECT", "EXAMINE"] {
        c.send(&format!("s {verb} \"INBOX\" (QRESYNC (42 1))\r\n"))
            .await;
        assert!(tagged(&c.until("s ").await).starts_with("s OK"));
        c.send(&format!("s {verb} \"INBOX (archive)\"\r\n")).await;
        assert!(tagged(&c.until("s ").await).starts_with("s NO"));
        c.send("f FETCH 1 (FLAGS)\r\n").await;
        assert!(tagged(&c.until("f ").await).starts_with("f NO"));
    }
}

#[tokio::test]
async fn subscription_survives_reconnect_and_leaves_mailbox_selectable() {
    let cert = cert();
    let (listener, addr) = listener().await;
    tokio::spawn(super::serve_tls(listener, directory(), cert.server.clone()));
    for (command, visible) in [
        ("UNSUBSCRIBE inbox", false),
        ("UNSUBSCRIBE INBOX", false),
        ("SUBSCRIBE INBOX", true),
    ] {
        let mut c = Client::connect_tls(addr, &cert).await;
        c.line().await;
        c.send(&format!("a LOGIN {USER} \"{PASSWORD}\"\r\n")).await;
        assert!(tagged(&c.until("a ").await).starts_with("a OK"));
        if command != "UNSUBSCRIBE inbox" {
            c.send("b LSUB \"\" INBOX\r\n").await;
            assert_eq!(c.until("b ").await.trim(), "b OK LSUB completed");
        }
        c.send(&format!("c {command}\r\n")).await;
        assert!(tagged(&c.until("c ").await).starts_with("c OK"));
        c.send("d LSUB \"\" INBOX\r\n").await;
        let folders = c.until("d ").await;
        assert_eq!(folders.contains("* LSUB "), visible, "{folders}");
        c.send("e SELECT INBOX\r\n").await;
        assert!(tagged(&c.until("e ").await).starts_with("e OK"));
    }
}

#[tokio::test]
async fn append_preserves_a_dated_literal_and_rejects_an_invalid_date_before_continuation() {
    let cert = cert();
    let (listener, addr) = listener().await;
    tokio::spawn(super::serve_tls(listener, directory(), cert.server.clone()));
    let mut client = Client::connect_tls(addr, &cert).await;
    client.line().await;
    client
        .send(&format!("a LOGIN {USER} \"{PASSWORD}\"\r\n"))
        .await;
    assert!(tagged(&client.until("a ").await).starts_with("a OK"));

    client
        .send("b APPEND INBOX \"31-Feb-2020 12:00:00 +0000\" {8}\r\n")
        .await;
    assert!(client.line().await.starts_with("b BAD"));
    client
        .send("c APPEND INBOX \" 1-Jan-1969 01:30:00 +0230\" {8}\r\n")
        .await;
    assert!(client.line().await.starts_with('+'));
    client.send("body1234\r\n").await;
    assert!(tagged(&client.until("c ").await).starts_with("c OK"));
    client.send("d SELECT INBOX\r\n").await;
    assert!(tagged(&client.until("d ").await).starts_with("d OK"));
    client.send("e FETCH 1 INTERNALDATE\r\n").await;
    let fetched = client.until("e ").await;
    assert!(fetched.contains("31-Dec-1968 23:00:00 +0000"), "{fetched}");
}
