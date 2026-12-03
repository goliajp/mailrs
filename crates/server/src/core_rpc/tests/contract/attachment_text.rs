//! Attachment text on both cores: the same mail with a PDF attached is
//! queued on delivery, read by the shared worker over each core's store,
//! and leaves the same text, outcome, number history and search hits.

use std::sync::Arc;

use base64::Engine as _;
use lopdf::{Dictionary, Document, Object, Stream, dictionary};
use mailrs_core::spool::SpoolEnvelope;
use mailrs_core_api::method::conversation::SearchConversationsRequest;
use mailrs_core_api::types::ConversationFilter;
use mailrs_core_sidestate::families::callback_numbers;
use mailrs_fastcore::attachment_text::KevyAttachmentText;
use mailrs_intake::attachment_text::{AttachmentTextStore, check_attachment_text_store, run_once};

use super::harness::{self, Cores, Diffs};
use super::intake::{Spools, envelope};
use super::{ALICE, BOB, accounts};

use crate::attachment_text::PgAttachmentText;

/// Ids each store mints for itself.
const MINTED: &[&str] = &["id", "mailbox_id", "created_at", "modseq"];
const SENDER: &str = "desk@hotel.example";
const WORD: &str = "zebrafinch";

/// A one-page PDF whose only text is `text`, in Helvetica.
fn pdf(text: &str) -> Vec<u8> {
    let mut doc = Document::with_version("1.5");
    let pages = doc.new_object_id();
    let font = doc.add_object(
        dictionary! { "Type" => "Font", "Subtype" => "Type1", "BaseFont" => "Helvetica" },
    );
    let content = format!("BT /F1 12 Tf 72 700 Td ({text}) Tj ET");
    let contents = doc.add_object(Stream::new(Dictionary::new(), content.into_bytes()));
    let page = doc.add_object(dictionary! {
        "Type" => "Page",
        "Parent" => pages,
        "MediaBox" => vec![0.into(), 0.into(), 612.into(), 792.into()],
        "Resources" => dictionary! { "Font" => dictionary! { "F1" => font } },
        "Contents" => contents,
    });
    doc.objects.insert(
        pages,
        Object::Dictionary(
            dictionary! { "Type" => "Pages", "Kids" => vec![page.into()], "Count" => 1 },
        ),
    );
    let catalog = doc.add_object(dictionary! { "Type" => "Catalog", "Pages" => pages });
    doc.trailer.set("Root", catalog);
    let mut out = Vec::new();
    doc.save_to(&mut out).expect("pdf");
    out
}

/// A letter to `to` from the desk, with `attachment` as a PDF when given.
fn letter(mid: &str, to: &str, attachment: Option<&[u8]>) -> Vec<u8> {
    let head = format!(
        "Received: from mx.hotel.example (192.0.2.7:25)\r\n\tby {} with ESMTP\r\n\
         \tfor <{to}>; Mon, 2 Nov 2026 10:00:00 +0000\r\n\
         From: Front Desk <{SENDER}>\r\nTo: {to}\r\nSubject: Your booking {mid}\r\n\
         Message-ID: <{mid}>\r\nDate: Mon, 2 Nov 2026 10:00:00 +0000\r\nMIME-Version: 1.0\r\n",
        harness::AUTHSERV
    );
    let Some(bytes) = attachment else {
        return format!("{head}Content-Type: text/plain\r\n\r\nno attachment here\r\n")
            .into_bytes();
    };
    let b64 = base64::engine::general_purpose::STANDARD.encode(bytes);
    let lines: Vec<&str> = b64
        .as_bytes()
        .chunks(76)
        .map(|c| std::str::from_utf8(c).expect("base64"))
        .collect();
    format!(
        "{head}Content-Type: multipart/mixed; boundary=XB\r\n\r\n\
         --XB\r\nContent-Type: text/plain\r\n\r\nplease see the attached\r\n\
         --XB\r\nContent-Type: application/pdf; name=booking.pdf\r\n\
         Content-Disposition: attachment; filename=booking.pdf\r\n\
         Content-Transfer-Encoding: base64\r\n\r\n{}\r\n--XB--\r\n",
        lines.join("\r\n")
    )
    .into_bytes()
}

fn to(rcpts: &[&str]) -> SpoolEnvelope {
    SpoolEnvelope {
        forward_paths: rcpts.iter().map(|r| r.to_string()).collect(),
        ..envelope(None)
    }
}

fn stores(c: &Cores) -> (Arc<KevyAttachmentText>, Arc<PgAttachmentText>) {
    let pg = &c.pg_core_state;
    (
        Arc::new(KevyAttachmentText(c.fastcore_state.clone())),
        Arc::new(PgAttachmentText {
            mailbox: pg.mailbox.clone(),
            maildir_root: pg.maildir_root.clone(),
            net_url: pg.net_url.clone(),
        }),
    )
}

async fn search(c: &Cores, d: &mut Diffs, user: &str) -> usize {
    let req = SearchConversationsRequest {
        query: WORD.into(),
        filter: ConversationFilter {
            limit: 20,
            ..Default::default()
        },
        quarantined: false,
    };
    let found = d.both(
        &format!("search_conversations {WORD} as {user}"),
        c.fastcore.search_conversations(user, &req).await,
        c.pg_core.search_conversations(user, &req).await,
        MINTED,
    );
    found.map(|(fc, _)| fc.items.len()).unwrap_or(0)
}

fn given(url: &str) -> Vec<callback_numbers::Given> {
    let mut conn = kevy_client::Connection::connect(url).expect("kevy");
    callback_numbers::given(&mut conn, ALICE, SENDER).expect("history")
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_pdf_attachment_is_read_alike_by_both_cores() {
    const FC: &str = "mem://attachment-text-fastcore";
    const PG: &str = "mem://attachment-text-pg-core";
    let c = harness::start_on(FC, PG).await;
    let mut d = Diffs::default();
    accounts::seed(&c, &mut d).await;
    let spools = Spools::new(&c);
    let (fc, pg) = stores(&c);
    let mid = "booking-1@hotel.example";
    let body = letter(
        mid,
        ALICE,
        Some(&pdf(&format!(
            "{WORD}: to change it, call us on 03-1234-5678"
        ))),
    );

    spools.arrive(&c, &to(&[ALICE]), &body).await;
    assert!(
        fc.queued(ALICE, mid).await.unwrap(),
        "fastcore did not queue"
    );
    assert!(
        pg.queued(ALICE, mid).await.unwrap(),
        "pg-core did not queue"
    );
    let (local, domain) = ALICE.split_once('@').unwrap();
    let mailboxes = [
        &c.fastcore_state.maildir_root,
        &c.pg_core_state.maildir_root,
    ]
    .map(|root| std::path::Path::new(root).join(domain).join(local));
    for dir in &mailboxes {
        std::fs::rename(dir, dir.with_extension("offline")).unwrap();
        std::fs::write(dir, b"mailbox unavailable").unwrap();
    }
    for _ in 0..=mailrs_intake::attachment_text::ATTEMPTS {
        let fc_round = run_once(&fc).await;
        let pg_round = run_once(&pg).await;
        assert_eq!(fc_round, pg_round);
        assert_eq!(
            (fc_round.taken, fc_round.no_file, fc_round.set_aside),
            (1, 0, 0)
        );
        assert!(fc.queued(ALICE, mid).await.unwrap());
        assert!(pg.queued(ALICE, mid).await.unwrap());
    }
    for dir in &mailboxes {
        std::fs::remove_file(dir).unwrap();
        std::fs::rename(dir.with_extension("offline"), dir).unwrap();
    }
    // A failed write must leave the job retryable, even after enough rounds
    // to set aside a repeatedly interrupted parser. This database is disposable.
    #[cfg(not(feature = "spg"))]
    {
        let pool = pg.mailbox.pool();
        sqlx::query("ALTER TABLE attachment_text_computed ADD CONSTRAINT test_store_offline CHECK (false) NOT VALID")
            .execute(pool).await.unwrap();
        for _ in 0..=mailrs_intake::attachment_text::ATTEMPTS {
            let round = run_once(&pg).await;
            assert_eq!((round.taken, round.extracted, round.set_aside), (1, 0, 0));
            assert!(pg.queued(ALICE, mid).await.unwrap());
            assert!(pg.state(mid).await.unwrap().is_none());
        }
        sqlx::query("ALTER TABLE attachment_text_computed DROP CONSTRAINT test_store_offline")
            .execute(pool)
            .await
            .unwrap();
    }
    let rounds = (run_once(&fc).await, run_once(&pg).await);
    assert_eq!(rounds.0, rounds.1, "the rounds differ");
    assert_eq!((rounds.0.extracted, rounds.0.stored), (1, 1));

    let texts = (fc.texts(mid).await.unwrap(), pg.texts(mid).await.unwrap());
    assert!(texts.0.len() == 1 && texts.0[0].contains(WORD), "{texts:?}");
    assert_eq!(texts.0, texts.1, "the stored text differs");
    let state = (fc.state(mid).await.unwrap(), pg.state(mid).await.unwrap());
    assert!(state.0.is_some());
    assert_eq!(state.0, state.1, "the stored outcome differs");
    let qr = (
        fc.qr_urls(mid).await.unwrap(),
        pg.qr_urls(mid).await.unwrap(),
    );
    assert_eq!(qr.0, qr.1, "the QR addresses differ");
    // The re-judge must use the URLs already read from attachments on either backend.
    let urls = vec!["https://hotel.example/check-in".to_owned()];
    fc.store_qr(mid, &urls).await.unwrap();
    pg.store_qr(mid, &urls).await.unwrap();
    let (fc_evidence, pg_evidence) = tokio::task::block_in_place(|| {
        use mailrs_intake::rejudge::RejudgeStore;
        (
            c.fastcore_state.extracted(mid).unwrap(),
            c.pg_core_state.pg_core().extracted(mid).unwrap(),
        )
    });
    assert_eq!(fc_evidence.texts, texts.0);
    assert_eq!(pg_evidence.texts, fc_evidence.texts);
    assert_eq!(fc_evidence.qr_urls, urls);
    assert_eq!(pg_evidence.qr_urls, urls);
    tokio::task::block_in_place(|| {
        use mailrs_core_routes::store::IntakeStore;
        use mailrs_intake::scam_report::ReportStore;
        let fc = c.fastcore_state.intake_core().fraud_inputs(mid).unwrap();
        let pg = c.pg_core_state.intake_core().fraud_inputs(mid).unwrap();
        for report in [fc, pg] {
            assert_eq!(report.attachment_texts, texts.0);
            assert_eq!(report.qr_urls, urls);
        }
    });
    let history = given(FC);
    assert_eq!(
        history
            .iter()
            .map(|g| g.number.as_str())
            .collect::<Vec<_>>(),
        ["0312345678"],
        "the number in the attachment was not kept"
    );
    assert_eq!(history, given(PG), "the cores kept different histories");
    assert_eq!(search(&c, &mut d, ALICE).await, 1, "alice's search");

    // the same message for a second reader, after it was read: not read
    // again, and found in the second reader's search too
    let again = letter(mid, BOB, Some(&pdf(&format!("{WORD}: nothing new"))));
    spools.arrive(&c, &to(&[BOB]), &again).await;
    let rounds = (run_once(&fc).await, run_once(&pg).await);
    assert_eq!(rounds.0, rounds.1, "the rounds differ");
    assert_eq!((rounds.0.already_done, rounds.0.extracted), (1, 0));
    assert_eq!(search(&c, &mut d, BOB).await, 1, "bob's search");
    assert!(fc.pending(10).await.unwrap().is_empty());
    assert!(pg.pending(10).await.unwrap().is_empty());

    assert!(
        d.0.is_empty(),
        "{} difference(s) between the cores:\n\n{}",
        d.0.len(),
        d.0.join("\n\n")
    );
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn both_stores_keep_attachment_text_as_the_contract_says() {
    let c = harness::start_on(
        "mem://attachment-store-fastcore",
        "mem://attachment-store-pg-core",
    )
    .await;
    let mut d = Diffs::default();
    accounts::seed(&c, &mut d).await;
    let spools = Spools::new(&c);
    let mid = "plain-1@hotel.example";
    spools
        .arrive(&c, &to(&[ALICE, BOB]), &letter(mid, ALICE, None))
        .await;
    let (fc, pg) = stores(&c);
    check_attachment_text_store(&*fc, ALICE, BOB, mid).await;
    check_attachment_text_store(&*pg, ALICE, BOB, mid).await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn attachment_backfill_pages_and_queues_qr_on_both_cores() {
    use mailrs_intake::attachment_text::{WITH_QR, version_here};
    let c = harness::start_on("mem://attachment-page-fc", "mem://attachment-page-pg").await;
    let mut diffs = Diffs::default();
    accounts::seed(&c, &mut diffs).await;
    assert!(diffs.0.is_empty());
    let spools = Spools::new(&c);
    let mid = "two-copies@hotel.example";
    spools
        .arrive(
            &c,
            &to(&[ALICE, BOB]),
            &letter(mid, ALICE, Some(&pdf(WORD))),
        )
        .await;
    let (fc, pg) = stores(&c);
    async fn older(store: &impl AttachmentTextStore, mid: &str) {
        for user in [ALICE, BOB] {
            store.dequeue(user, mid).await.unwrap();
        }
        store
            .store(
                mid,
                &[],
                &mailrs_mailbox::AttachmentTextState {
                    version: version_here() & !WITH_QR,
                    ..Default::default()
                },
            )
            .await
            .unwrap();
    }
    older(&*fc, mid).await;
    older(&*pg, mid).await;
    for base in [&c.fastcore_http, &c.pg_core_http] {
        let page = |query: Vec<(&str, String)>| {
            let mut url = reqwest::Url::parse(&format!(
                "{base}/v1/admin/maintenance:backfill-attachment-text"
            ))
            .unwrap();
            url.query_pairs_mut().extend_pairs(query);
            reqwest::Client::new().post(url).send()
        };
        let first: serde_json::Value =
            page(vec![("select", "qr_only".into()), ("limit", "1".into())])
                .await
                .unwrap()
                .error_for_status()
                .unwrap()
                .json()
                .await
                .unwrap();
        let needs_qr = u64::from(version_here() & WITH_QR != 0);
        assert_eq!(first["qr_only"], needs_qr);
        assert_eq!(first["already_done"], 1 - needs_qr);
        assert_eq!(first["queued"], 0);
        assert_eq!(first["done"], false);
        assert_eq!(first["next_after"]["user"], ALICE);
        let args = vec![
            ("select", "qr_only".into()),
            ("dry_run", "false".into()),
            ("after_user", ALICE.into()),
            (
                "after_thread",
                first["next_after"]["thread"].as_str().unwrap().into(),
            ),
        ];
        let last: serde_json::Value = page(args.clone())
            .await
            .unwrap()
            .error_for_status()
            .unwrap()
            .json()
            .await
            .unwrap();
        assert_eq!(last["queued"], needs_qr);
        assert_eq!(last["done"], true);
        let retry: serde_json::Value = page(args)
            .await
            .unwrap()
            .error_for_status()
            .unwrap()
            .json()
            .await
            .unwrap();
        assert_eq!(retry["already_queued"], needs_qr);
        assert_eq!(retry["queued"], 0);
    }
}

#[cfg(target_os = "linux")]
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn postgres_text_backlog_persists_stop_and_resumes_without_queueing_twice() {
    use crate::core_rpc::handlers::attachment_backlog::step;
    let c = harness::start_on("mem://backlog-stop-fc", "mem://backlog-stop-pg").await;
    let mut d = Diffs::default();
    accounts::seed(&c, &mut d).await;
    assert!(d.0.is_empty());
    let mid = "backlog@hotel.example";
    Spools::new(&c)
        .arrive(&c, &to(&[ALICE]), &letter(mid, ALICE, Some(&pdf(WORD))))
        .await;
    let (_, pg) = stores(&c);
    pg.dequeue(ALICE, mid).await.unwrap();
    let request = |q: &str| {
        reqwest::Client::new()
            .post(format!(
                "{}/v1/admin/maintenance:backfill-attachment-text?{q}",
                c.pg_core_http
            ))
            .send()
    };
    macro_rules! report {
        ($q:expr) => {
            request($q)
                .await
                .unwrap()
                .error_for_status()
                .unwrap()
                .json::<serde_json::Value>()
                .await
                .unwrap()
        };
    }
    assert!(report!("select=status").is_null());
    report!("select=text&dry_run=false&max_rss_mb=0");
    step(&c.pg_core_state).await.unwrap();
    assert_eq!(report!("select=status")["state"], "paused_memory");
    report!("select=text&dry_run=false");
    let user_dir = crate::body::user_root(&c.pg_core_state.maildir_root, ALICE).unwrap();
    let offline = user_dir.with_extension("offline");
    std::fs::rename(&user_dir, &offline).unwrap();
    step(&c.pg_core_state).await.unwrap();
    let paused = report!("select=status");
    assert_eq!(paused["state"], "paused_storage");
    assert_eq!(paused["messages_walked"], 0);
    assert!(paused["after_thread"].is_null());
    std::fs::rename(offline, user_dir).unwrap();
    report!("select=text&dry_run=false");
    let (one, two) = tokio::join!(step(&c.pg_core_state), step(&c.pg_core_state));
    one.unwrap();
    two.unwrap();
    assert!(
        pg.queued(ALICE, mid).await.unwrap(),
        "both workers returned without a queue entry: {}",
        report!("select=status")
    );
    let stopped = report!("select=text&stop=true");
    assert_eq!(stopped["state"], "stopped");
    assert_eq!(stopped["queued"], 1);
    step(&c.pg_core_state).await.unwrap();
    assert_eq!(report!("select=status"), stopped);
    report!("select=text&dry_run=false");
    step(&c.pg_core_state).await.unwrap();
    assert_eq!(report!("select=status")["state"], "running");
    let round = run_once(&pg).await;
    assert_eq!(round.extracted, 1);
    step(&c.pg_core_state).await.unwrap();
    let done = report!("select=status");
    assert_eq!(done["state"], "done");
    assert_eq!(done["messages_walked"], 1);
    assert_eq!(done["queued"], 1);
    report!("select=text&dry_run=false");
    step(&c.pg_core_state).await.unwrap();
    step(&c.pg_core_state).await.unwrap();
    assert_eq!(report!("select=status")["queued"], 0);
}
