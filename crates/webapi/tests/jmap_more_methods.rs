//! The JMAP methods beyond reading and filing, against the real router, a
//! real fastcore and a real kevy-server: the vacation reply, search
//! snippets, attachments on a new message, a held submission that is
//! listed, changed and cancelled, copying from another account, and the
//! same API over a WebSocket with push.

mod live;

#[path = "jmap_more_methods/blobs.rs"]
mod blobs;
#[path = "jmap_more_methods/creation.rs"]
mod creation;
#[path = "jmap_more_methods/filters.rs"]
mod filters;
#[path = "jmap_more_methods/identities.rs"]
mod identities;
#[path = "jmap_more_methods/sockets.rs"]
mod sockets;
#[path = "jmap_more_methods/submissions.rs"]
mod submissions;
#[path = "jmap_more_methods/vacation.rs"]
mod vacation;

use std::time::Duration;

use reqwest::Method;
use serde_json::{Value, json};

const ALICE: &str = "alice@example.test";
const BOB: &str = "bob@example.test";
const ORIGIN: &str = "https://mail.example.test";
const USING: [&str; 4] = [
    "urn:ietf:params:jmap:core",
    "urn:ietf:params:jmap:mail",
    "urn:ietf:params:jmap:submission",
    "urn:ietf:params:jmap:vacationresponse",
];

async fn jmap(live: &live::Live, token: &str, calls: Value) -> Value {
    let (status, body) = live
        .call(
            Method::POST,
            "/jmap/api/",
            token,
            Some(json!({ "using": USING, "methodCalls": calls })),
        )
        .await;
    assert_eq!(status, 200, "{body}");
    body
}

/// The first answer's arguments.
async fn one(live: &live::Live, token: &str, call: Value) -> Value {
    let r = jmap(live, token, json!([call])).await;
    r["methodResponses"][0][1].clone()
}

fn message(subject: &str, from: &str, body: &str) -> String {
    format!(
        "From: {from}\r\nTo: friend@partner.example\r\nSubject: {subject}\r\nMessage-ID: <{}@partner.example>\r\nDate: Sun, 01 Nov 2026 09:00:00 +0000\r\n\r\n{body}\r\n",
        subject.replace(' ', "-")
    )
}

async fn upload(live: &live::Live, token: &str, account: &str, bytes: &[u8]) -> String {
    let r: Value = live
        .http
        .post(format!("{}/jmap/upload/{account}/", live.base))
        .bearer_auth(token)
        .header("content-type", "application/octet-stream")
        .body(bytes.to_vec())
        .send()
        .await
        .expect("upload")
        .json()
        .await
        .expect("upload body");
    r["blobId"].as_str().expect("blobId").to_string()
}

/// Import `raw` into the inbox; its id.
async fn import(live: &live::Live, token: &str, account: &str, raw: &str) -> String {
    let blob = upload(live, token, account, raw.as_bytes()).await;
    let r = one(
        live,
        token,
        json!(["Email/import", { "emails": { "e": { "blobId": blob, "mailboxIds": { "inbox": true } } } }, "0"]),
    )
    .await;
    r["created"]["e"]["id"]
        .as_str()
        .unwrap_or_else(|| panic!("{r}"))
        .to_string()
}

#[test]
fn the_other_jmap_methods_work_against_a_real_core() {
    let rt = tokio::runtime::Builder::new_multi_thread()
        .worker_threads(4)
        .enable_all()
        .build()
        .expect("runtime");
    let outcome = rt.block_on(rt.spawn(async {
        tokio::time::timeout(Duration::from_secs(300), scenario())
            .await
            .expect("the scenario did not finish within 5 minutes")
    }));
    rt.shutdown_background();
    if let Err(e) = outcome {
        std::panic::resume_unwind(e.into_panic());
    }
}

async fn scenario() {
    let (_kevy, kevy) = mailrs_test_docker::kevy::kevy_server().await;
    let maildir = tempfile::tempdir().expect("maildir");
    let uploads = tempfile::tempdir().expect("uploads");
    // SAFETY: the only test in this binary, before anything reads them
    unsafe {
        std::env::set_var("MAILRS_KEVY_URL", &kevy);
        std::env::set_var("MAILRS_HOSTNAME", "mail.example.test");
        std::env::set_var("MAILRS_MAILDIR", maildir.path());
        std::env::set_var("MAILRS_JMAP_UPLOAD_DIR", uploads.path());
        std::env::set_var("MAILRS_WEB_ORIGINS", ORIGIN);
    }
    let live = live::start(&kevy).await;
    for who in [ALICE, BOB] {
        live.add_account(who, "pw").await;
    }
    let alice = live.login(ALICE, "pw").await;
    let bob = live.login(BOB, "pw").await;

    let (_, session) = live.call(Method::GET, "/jmap/session", &alice, None).await;
    assert!(
        session["capabilities"]["urn:ietf:params:jmap:vacationresponse"].is_object(),
        "{session}"
    );
    let caps = &session["accounts"][ALICE]["accountCapabilities"];
    assert!(caps["urn:ietf:params:jmap:submission"]["maxDelayedSend"].as_u64() > Some(0));

    identities::sender_identities(&live, &kevy, &alice, &bob).await;
    vacation::vacation(&live, &alice).await;
    snippets(&live, &alice, &bob).await;
    submissions::submissions(&live, &alice, &bob).await;
    creation::draft_and_send_in_one_request(&live, &alice).await;
    filters::header_filters_look_in_their_header(&live, &alice).await;
    copy(&live, &alice).await;
    sockets::websocket(&live, &alice).await;
    sockets::limits_alike(&live, &alice).await;
    sockets::reconnect_catches_up(&live, &alice).await;
    blobs::blobs_not_yours(&live, &alice, &bob).await;
    blobs::inline_image(&live, &alice).await;
}

async fn snippets(live: &live::Live, alice: &str, bob: &str) {
    let id = import(
        live,
        alice,
        ALICE,
        &message(
            "Quarterly invoice",
            "Shop <shop@partner.example>",
            "Your invoice for <March> is attached.",
        ),
    )
    .await;
    let bobs = import(
        live,
        bob,
        BOB,
        &message("Bob invoice", "Shop <shop@partner.example>", "invoice"),
    )
    .await;
    let r = one(
        live,
        alice,
        json!(["SearchSnippet/get", { "filter": { "text": "invoice" }, "emailIds": [id, "M999999"] }, "0"]),
    )
    .await;
    assert_eq!(r["list"][0]["emailId"], id, "{r}");
    assert_eq!(r["list"][0]["subject"], "Quarterly <mark>invoice</mark>");
    let preview = r["list"][0]["preview"].as_str().expect("preview");
    assert!(
        preview.contains("<mark>invoice</mark>") && preview.contains("&lt;March&gt;"),
        "{preview}"
    );
    assert_eq!(r["notFound"], json!(["M999999"]));
    // another account's message is not found, even under its own id
    if bobs != id {
        let r = one(
            live,
            alice,
            json!(["SearchSnippet/get", { "filter": { "text": "invoice" }, "emailIds": [bobs] }, "0"]),
        )
        .await;
        assert_eq!(r["notFound"], json!([bobs]), "{r}");
    }
}

async fn identity(live: &live::Live, token: &str) -> String {
    let r = one(live, token, json!(["Identity/get", {}, "i"])).await;
    r["list"][0]["id"].as_str().expect("identity").to_string()
}

async fn copy(live: &live::Live, alice: &str) {
    let same = one(
        live,
        alice,
        json!(["Email/copy", { "fromAccountId": ALICE, "create": {} }, "0"]),
    )
    .await;
    assert_eq!(same["type"], "invalidArguments", "{same}");
    let other = one(
        live,
        alice,
        json!(["Email/copy", { "fromAccountId": BOB, "create": {} }, "0"]),
    )
    .await;
    assert_eq!(other["type"], "fromAccountNotFound", "{other}");
}
