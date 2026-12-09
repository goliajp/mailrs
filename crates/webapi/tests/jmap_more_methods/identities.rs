//! Sender identities: an email group and a masked address are offered to
//! their member and owner only, and withdrawn when that ends.

use serde_json::json;

use super::{ALICE, live, one};

pub(super) async fn sender_identities(live: &live::Live, kevy: &str, alice: &str, bob: &str) {
    use base64::Engine as _;
    use mailrs_core_sidestate::families::{email_groups, masked_email};

    let group = "team@example.test";
    let mask = "private@example.test";
    let id = |address: &str| {
        format!(
            "I{}",
            base64::engine::general_purpose::URL_SAFE_NO_PAD.encode(address)
        )
    };
    let mut db = kevy_client::Connection::connect(kevy).unwrap();
    let row = json!({"id": 4, "address": group}).to_string();
    db.hset(
        email_groups::GROUPS_KEY.as_bytes(),
        &[(b"4".as_slice(), row.as_bytes())],
    )
    .unwrap();
    let members = email_groups::members_key(4);
    db.sadd(members.as_bytes(), &[ALICE.as_bytes()]).unwrap();
    masked_email::create_at(&mut db, ALICE, mask, &Default::default(), 1).unwrap();

    let bulk = one(live, alice, json!(["Identity/get", {}, "i"])).await;
    let emails: Vec<_> = bulk["list"]
        .as_array()
        .unwrap()
        .iter()
        .map(|item| item["email"].as_str().unwrap())
        .collect();
    assert_eq!(emails, [ALICE, group]);
    let request = json!(["Identity/get", {"ids": [id(group), id(mask)]}, "i"]);
    let mine = one(live, alice, request.clone()).await;
    assert_eq!(mine["list"].as_array().unwrap().len(), 2, "{mine}");
    assert_eq!(mine["state"], bulk["state"]);
    let other = one(live, bob, request.clone()).await;
    assert_eq!(other["notFound"], json!([id(group), id(mask)]));

    db.srem(members.as_bytes(), &[ALICE.as_bytes()]).unwrap();
    masked_email::update(
        &mut db,
        ALICE,
        mask,
        masked_email::Patch {
            state: Some(masked_email::State::Disabled),
            ..Default::default()
        },
    )
    .unwrap();
    let revoked = one(live, alice, request).await;
    assert_eq!(revoked["notFound"], json!([id(group), id(mask)]));
    assert_ne!(revoked["state"], mine["state"]);
}
