use mailrs_core_sidestate::families::outbound::send_limit;

use crate::harness::{Client, ME, files_under, receiver};

/// One message from [`ME`] to `rcpt`; the final reply.
async fn submit(port: u16, rcpt: &str) -> String {
    let mut c = Client::signed_in(port).await;
    assert!(c.say(&format!("MAIL FROM:<{ME}>")).await.starts_with("250"));
    assert!(c.say(&format!("RCPT TO:<{rcpt}>")).await.starts_with("250"));
    assert!(c.say("DATA").await.starts_with("354"));
    c.say(&format!(
        "From: <{ME}>\r\nTo: {rcpt}\r\nSubject: hi\r\n\r\nhello\r\n."
    ))
    .await
}

#[tokio::test]
async fn a_submission_over_the_daily_limit_is_deferred_and_not_spooled() {
    let url = format!("mem://send-limit-smtp-{}", std::process::id());
    // held for the whole test: the in-process store goes with its last
    // connection
    let mut kv = kevy_client::Connection::connect(&url).unwrap();
    send_limit::set_override(
        &mut kv,
        ME,
        send_limit::Limits {
            messages: 1,
            recipients: 10,
        },
    )
    .unwrap();
    let rx = receiver("send-limit-smtp", Some(&url)).await;

    let r = submit(rx.port, "a@remote.example").await;
    assert!(r.starts_with("250"), "{r}");
    let r = submit(rx.port, "b@remote.example").await;
    assert!(r.starts_with("451 4.7.1"), "{r}");
    assert!(r.contains("try again in"), "{r}");

    assert_eq!(
        files_under(&rx.spool).len(),
        1,
        "the deferred message was spooled"
    );
    let (refused, accounts) =
        send_limit::refused_recently(&mut kv, chrono::Utc::now().timestamp()).unwrap();
    assert_eq!((refused, accounts), (1, vec![ME.to_string()]));
}
