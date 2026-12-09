//! Attachments on a new message and email submissions: held, listed,
//! cancelled, sent at once, and refused past the delay limit.

use reqwest::Method;
use serde_json::{Value, json};

use super::{ALICE, BOB, identity, live, one, upload};

/// A draft from Alice carrying `blob` as an attachment; its id.
async fn draft(live: &live::Live, alice: &str, subject: &str, blob: Option<&str>) -> String {
    let attachments = match blob {
        Some(b) => json!([{ "blobId": b, "type": "application/pdf", "name": "plan.pdf" }]),
        None => json!([]),
    };
    let r = one(
        live,
        alice,
        json!(["Email/set", { "create": { "d": {
            "mailboxIds": { "drafts": true }, "keywords": { "$draft": true },
            "from": [{ "email": ALICE }], "to": [{ "email": "carol@partner.example" }],
            "subject": subject,
            "textBody": [{ "partId": "1", "type": "text/plain" }],
            "bodyValues": { "1": { "value": "see attached" } },
            "attachments": attachments,
        } } }, "0"]),
    )
    .await;
    r["created"]["d"]["id"]
        .as_str()
        .unwrap_or_else(|| panic!("{r}"))
        .to_string()
}

pub(super) async fn submissions(live: &live::Live, alice: &str, bob: &str) {
    // attachments by blobId: an upload of one's own, not another's
    let pdf = b"%PDF-1.4 the plan";
    let blob = upload(live, alice, ALICE, pdf).await;
    let id = draft(live, alice, "The plan", Some(&blob)).await;
    let got = one(
        live,
        alice,
        json!(["Email/get", { "ids": [id], "properties": ["attachments"] }, "0"]),
    )
    .await;
    let att = &got["list"][0]["attachments"][0];
    assert_eq!(att["name"], "plan.pdf", "{got}");
    assert_eq!(att["type"], "application/pdf");
    let part: Vec<u8> = live
        .http
        .get(format!(
            "{}/jmap/download/{ALICE}/{}/plan.pdf",
            live.base,
            att["blobId"].as_str().unwrap()
        ))
        .bearer_auth(alice)
        .send()
        .await
        .expect("download")
        .bytes()
        .await
        .expect("bytes")
        .to_vec();
    assert_eq!(part, pdf);
    let bobs_blob = upload(live, bob, BOB, b"bob's file").await;
    let r = one(
        live,
        alice,
        json!(["Email/set", { "create": { "d": {
            "mailboxIds": { "drafts": true }, "from": [{ "email": ALICE }],
            "textBody": [{ "partId": "1", "type": "text/plain" }],
            "bodyValues": { "1": { "value": "x" } },
            "attachments": [{ "blobId": bobs_blob, "type": "text/plain" }],
        } } }, "0"]),
    )
    .await;
    assert_eq!(r["notCreated"]["d"]["type"], "blobNotFound", "{r}");

    // held for an hour: pending, listed, then cancelled
    let identity = identity(live, alice).await;
    let before = one(
        live,
        alice,
        json!(["EmailSubmission/get", { "ids": [] }, "0"]),
    )
    .await;
    let s0 = before["state"].as_str().expect("state").to_string();
    let r = one(
        live,
        alice,
        json!(["EmailSubmission/set", { "create": { "k": {
            "emailId": id, "identityId": identity,
            "envelope": {
                "mailFrom": { "email": ALICE, "parameters": { "HOLDFOR": "3600" } },
                "rcptTo": [{ "email": "carol@partner.example" }]
            }
        } } }, "0"]),
    )
    .await;
    assert_eq!(r["created"]["k"]["undoStatus"], "pending", "{r}");
    let sub = r["created"]["k"]["id"].as_str().expect("id").to_string();
    assert_eq!(r["oldState"], s0);
    let got = one(
        live,
        alice,
        json!(["EmailSubmission/get", { "ids": [sub] }, "0"]),
    )
    .await;
    let o = &got["list"][0];
    assert_eq!(o["undoStatus"], "pending", "{got}");
    assert_eq!(o["emailId"], id);
    assert_eq!(o["identityId"], identity);
    assert_eq!(
        o["deliveryStatus"]["carol@partner.example"]["delivered"],
        "queued"
    );
    let send_at = chrono::DateTime::parse_from_rfc3339(o["sendAt"].as_str().unwrap())
        .unwrap()
        .timestamp();
    let now = chrono::Utc::now().timestamp();
    assert!((now + 3500..=now + 3700).contains(&send_at), "{o}");
    let ch = one(
        live,
        alice,
        json!(["EmailSubmission/changes", { "sinceState": s0 }, "0"]),
    )
    .await;
    assert_eq!(ch["created"], json!([sub]), "{ch}");
    // another account does not see it
    let theirs = one(
        live,
        bob,
        json!(["EmailSubmission/get", { "ids": [sub] }, "0"]),
    )
    .await;
    assert_eq!(theirs["notFound"], json!([sub]), "{theirs}");
    let r = one(
        live,
        alice,
        json!(["EmailSubmission/set", { "update": { (sub.clone()): { "undoStatus": "canceled" } } }, "0"]),
    )
    .await;
    assert!(r["updated"].get(&sub).is_some(), "{r}");
    let got = one(
        live,
        alice,
        json!(["EmailSubmission/get", { "ids": [sub] }, "0"]),
    )
    .await;
    assert_eq!(got["list"][0]["undoStatus"], "canceled", "{got}");
    let (_, sends) = live.call(Method::GET, "/api/mail/sends", alice, None).await;
    assert!(sends.to_string().contains("\"cancelled\""), "{sends}");
    // the cancel is a new fact beside the one that it was scheduled, on the
    // send and in the audit log; the send itself is still there
    let held = sends
        .as_array()
        .and_then(|l| l.iter().find(|s| s["subject"] == "The plan"))
        .expect("the held send is still listed");
    assert_eq!(held["status"], "cancelled");
    let send_id = held["send_id"].as_str().expect("send_id").to_string();
    let url = std::env::var("MAILRS_KEVY_URL").expect("kevy url");
    let (events, audit) = tokio::task::spawn_blocking(move || {
        use mailrs_core_sidestate::families::send as sendfam;
        let mut c = kevy_client::Connection::connect(&url).expect("kevy");
        let events = sendfam::events(&mut c, ALICE, &send_id).expect("events");
        let audit: Vec<(String, String)> = c
            .lrange(mailrs_core_sidestate::keys::admin::AUDIT_LOG, 0, 50)
            .expect("audit")
            .iter()
            .filter_map(|b| serde_json::from_slice::<Value>(b).ok())
            .filter(|f| f["target"] == json!(send_id))
            .map(|f| {
                (
                    f["action"].as_str().unwrap_or("").to_string(),
                    f["actor"].as_str().unwrap_or("").to_string(),
                )
            })
            .collect();
        (events, audit)
    })
    .await
    .expect("read");
    let kinds: Vec<&str> = events.iter().map(|e| e.kind.as_str()).collect();
    assert_eq!(kinds, ["scheduled", "cancelled"], "{events:?}");
    assert!(events.iter().all(|e| e.by == ALICE), "{events:?}");
    assert!(events[0].send_at.is_some());
    let actions: Vec<&str> = audit.iter().map(|(a, _)| a.as_str()).collect();
    assert!(
        actions.contains(&"send.scheduled") && actions.contains(&"send.cancelled"),
        "{audit:?}"
    );

    // sent at once: final, and cannot be taken back
    let now_id = draft(live, alice, "Right now", None).await;
    let r = one(
        live,
        alice,
        json!(["EmailSubmission/set", { "create": { "n": { "emailId": now_id, "identityId": identity } } }, "0"]),
    )
    .await;
    assert_eq!(r["created"]["n"]["undoStatus"], "final", "{r}");
    let sent = r["created"]["n"]["id"].as_str().unwrap().to_string();
    let r = one(
        live,
        alice,
        json!(["EmailSubmission/set", { "update": { (sent.clone()): { "undoStatus": "canceled" } } }, "0"]),
    )
    .await;
    assert_eq!(r["notUpdated"][&sent]["type"], "cannotUnsend", "{r}");
    let r = one(
        live,
        alice,
        json!(["EmailSubmission/set", { "create": { "x": {
            "emailId": now_id, "identityId": identity,
            "envelope": { "mailFrom": { "email": ALICE, "parameters": { "HOLDFOR": "99999999" } },
                          "rcptTo": [{ "email": "carol@partner.example" }] }
        } } }, "0"]),
    )
    .await;
    assert_eq!(
        r["notCreated"]["x"]["type"], "invalidProperties",
        "longer than maxDelayedSend: {r}"
    );
    // the same cap by date: 31 days from now
    let late = (chrono::Utc::now() + chrono::Duration::days(31))
        .to_rfc3339_opts(chrono::SecondsFormat::Secs, true);
    let r = one(
        live,
        alice,
        json!(["EmailSubmission/set", { "create": { "y": {
            "emailId": now_id, "identityId": identity,
            "envelope": { "mailFrom": { "email": ALICE, "parameters": { "HOLDUNTIL": late } },
                          "rcptTo": [{ "email": "carol@partner.example" }] }
        } } }, "0"]),
    )
    .await;
    assert_eq!(r["notCreated"]["y"]["type"], "invalidProperties", "{r}");
    let (_, sends) = live.call(Method::GET, "/api/mail/sends", alice, None).await;
    let queued = sends.as_array().map_or(0, |l| l.len());
    assert_eq!(queued, 2, "a refused submission queued nothing: {sends}");
}
