use std::fs;

use base64::{Engine as _, engine::general_purpose::URL_SAFE_NO_PAD};
use sha2::{Digest, Sha256};

use crate::harness::{Client, REAL, SPF_DOMAIN, files_under, receiver};

async fn send(port: u16) -> String {
    let mut client = Client::connect(port).await;
    let from = format!("sender@{SPF_DOMAIN}");
    assert!(
        client
            .say(&format!("MAIL FROM:<{from}>"))
            .await
            .starts_with("250")
    );
    assert!(
        client
            .say(&format!("RCPT TO:<{REAL}>"))
            .await
            .starts_with("250")
    );
    assert!(client.say("DATA").await.starts_with("354"));
    client
        .say(&format!(
            "From: {from}\r\nTo: {REAL}\r\nSubject: queue recovery\r\n\r\nkeep this body\r\n."
        ))
        .await
}

#[tokio::test]
async fn a_queue_write_error_defers_the_message_until_the_sender_retries() {
    let rx = receiver("spool-error-retry", None).await;
    let incoming = rx.spool.join("incoming");
    mailrs_maildir::Maildir::create_cached(&incoming).unwrap();
    let new = incoming.join("new");
    fs::remove_dir(&new).unwrap();
    fs::write(&new, b"unavailable").unwrap();

    let deferred = send(rx.port).await;
    assert!(deferred.starts_with("451 4.3.0"), "{deferred}");
    assert!(!deferred.contains("queued"));
    assert_eq!(fs::read_dir(incoming.join("tmp")).unwrap().count(), 0);
    assert_eq!(fs::read(&new).unwrap(), b"unavailable");
    fs::remove_file(&new).unwrap();
    fs::create_dir(&new).unwrap();

    let accepted = send(rx.port).await;
    let name = fs::read_dir(&new)
        .unwrap()
        .next()
        .unwrap()
        .unwrap()
        .file_name();
    let digest = Sha256::digest(name.to_str().unwrap().as_bytes());
    let id = URL_SAFE_NO_PAD.encode(&digest[..16]);
    assert_eq!(accepted.trim_end(), format!("250 2.0.0 OK: queued as {id}"));
    let files = files_under(&rx.spool);
    assert_eq!(files.len(), 1);
    let (_, body) = mailrs_core::spool::decode_spool_blob(&files[0]).unwrap();
    assert!(String::from_utf8_lossy(body).contains("keep this body"));
}
