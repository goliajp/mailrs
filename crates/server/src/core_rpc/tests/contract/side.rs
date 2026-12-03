//! Side state each core serves from network kevy (drafts, signatures,
//! templates, webhooks).

use mailrs_core_api::method::admin::{
    CreateWebhookRequest, SaveDraftRequest, SaveSignatureRequest, SaveTemplateRequest,
};

use super::ALICE;
use super::harness::{Cores, Diffs};

/// Ids and times each store mints for itself.
const MINTED: &[&str] = &["id", "created_at", "updated_at", "signing_secret"];

pub(super) async fn run(c: &Cores, d: &mut Diffs) {
    let (fc, pg) = (&c.fastcore, &c.pg_core);
    super::side_drafts::drafts_with_files(c, d).await;

    let req = SaveDraftRequest {
        id: None,
        to: "bob@partner.test".into(),
        cc: String::new(),
        bcc: String::new(),
        subject: "Draft".into(),
        body: "text".into(),
        body_layout: None,
        reply_to_thread_id: None,
        from: "alias@golia.test".into(),
        scheduled_at: Some(1_800_000_000),
        attachments: None,
    };
    let saved = d.both(
        "save_draft",
        fc.save_draft(ALICE, &req).await,
        pg.save_draft(ALICE, &req).await,
        MINTED,
    );
    let (fc_list, pg_list) = (fc.list_drafts(ALICE).await, pg.list_drafts(ALICE).await);
    // the comparison passes when both drop the fields alike
    for (core, list) in [("fastcore", &fc_list), ("pg-core", &pg_list)] {
        let draft = &list.as_ref().unwrap().items[0];
        assert_eq!(draft.from, "alias@golia.test", "{core}");
        assert_eq!(draft.scheduled_at, Some(1_800_000_000), "{core}");
    }
    d.both("list_drafts", fc_list, pg_list, MINTED);
    if let Some((a, b)) = saved {
        d.both(
            "delete_draft",
            fc.delete_draft(ALICE, a.id).await,
            pg.delete_draft(ALICE, b.id).await,
            &[],
        );
    }
    d.both(
        "list_drafts after delete",
        fc.list_drafts(ALICE).await,
        pg.list_drafts(ALICE).await,
        MINTED,
    );

    let req = SaveSignatureRequest {
        name: "work".into(),
        html: "<p>A</p>".into(),
        text_content: "A".into(),
        is_default: true,
    };
    let saved = d.both(
        "save_signature",
        fc.save_signature(ALICE, &req).await,
        pg.save_signature(ALICE, &req).await,
        MINTED,
    );
    if let Some((a, b)) = saved {
        d.both(
            "delete_signature",
            fc.delete_signature(ALICE, a.id).await,
            pg.delete_signature(ALICE, b.id).await,
            &[],
        );
    }

    let req = SaveTemplateRequest {
        name: "thanks".into(),
        subject: "Thanks".into(),
        html_body: String::new(),
        text_body: "Thank you".into(),
        category: "general".into(),
        is_default: false,
    };
    let saved = d.both(
        "save_template",
        fc.save_template(ALICE, &req).await,
        pg.save_template(ALICE, &req).await,
        MINTED,
    );
    d.both(
        "list_templates",
        fc.list_templates(ALICE).await,
        pg.list_templates(ALICE).await,
        MINTED,
    );
    if let Some((a, b)) = saved {
        d.both(
            "delete_template",
            fc.delete_template(ALICE, a.id).await,
            pg.delete_template(ALICE, b.id).await,
            &[],
        );
    }

    let req = CreateWebhookRequest {
        account_address: ALICE.into(),
        url: "https://hooks.partner.test/in".into(),
        event_type: "new_message".into(),
        filter_sender: None,
        filter_thread_id: None,
    };
    let made = d.both(
        "create_webhook",
        fc.create_webhook(&req).await,
        pg.create_webhook(&req).await,
        MINTED,
    );
    d.both(
        "list_webhooks",
        fc.list_webhooks(ALICE).await,
        pg.list_webhooks(ALICE).await,
        MINTED,
    );
    for (base, store) in [
        (&c.fastcore_http, super::harness::FASTCORE_KEVY),
        (&c.pg_core_http, super::harness::PG_CORE_KEVY),
    ] {
        let url = format!("{base}/v1/admin/accounts/{ALICE}/webhook-subscriptions");
        let response = reqwest::get(&url).await.expect("list webhook inventory");
        assert_eq!(response.status(), 200);
        let body: serde_json::Value = response.json().await.expect("inventory document");
        let rows = body["items"].as_array().expect("subscriptions");
        assert!(!rows.is_empty());
        assert!(rows.iter().all(|r| r.get("signing_secret").is_none()));
        let mut db = kevy_client::Connection::connect(store).expect("side store");
        let key = format!("admin:webhooks:{ALICE}");
        db.hset(
            key.as_bytes(),
            &[(b"invalid".as_slice(), b"broken".as_slice())],
        )
        .unwrap();
        assert_eq!(reqwest::get(&url).await.unwrap().status(), 500);
        db.hdel(key.as_bytes(), &[b"invalid"]).unwrap();
    }
    if let Some((a, b)) = made {
        d.both(
            "delete_webhook",
            fc.delete_webhook(a.id).await,
            pg.delete_webhook(b.id).await,
            &[],
        );
    }
}
