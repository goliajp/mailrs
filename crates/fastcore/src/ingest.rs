//! Taking mail from the ingest source into the store.
//!
//! What a message says about itself (its id, date, thread, preview, whether
//! the user wrote it, its category) and what every arrival tells the rest
//! of the system come from `mailrs_intake`, shared with the SQL core; the
//! writes to this store are here.

use std::sync::Arc;

use mailrs_intake::arrival::{Arrival, derive};
use mailrs_intake::effects;

use crate::FastcoreState;
use crate::headers::Threads;

mod steps;
use steps::*;

/// Write-through ingest for a file the spool drain just delivered to
/// maildir: thread aggregate + message wire + uid + side sinks, all at
/// delivery time.
///
/// Before this existed the drain wrote ONLY maildir and relied on the
/// periodic self-heal to surface the message — but self-heal handles
/// just two shapes (thread hash missing / messages zset empty), so a
/// reply landing in an EXISTING thread never became visible.
/// Self-heal remains the crash-recovery backstop; this is the primary
/// path.
pub(crate) fn ingest_delivered_file(
    state: &Arc<FastcoreState>,
    addr: &str,
    blob_ref: &str,
    body: &[u8],
    target_folder: &str,
    // The receiver's four-layer verdict, as JSON, when it found
    // anything. `None` on every other path — an IMAP APPEND and a
    // bounce were never examined, and an absent verdict says so.
    fraud_verdict: Option<&str>,
) {
    ingest_with_uid(
        state,
        addr,
        blob_ref,
        body,
        target_folder,
        fraud_verdict,
        None,
    );
}

/// For IMAP filing, index the destination under the UID promised by APPEND or COPY.
pub(crate) fn ingest_with_uid(
    state: &Arc<FastcoreState>,
    addr: &str,
    blob_ref: &str,
    body: &[u8],
    target_folder: &str,
    fraud_verdict: Option<&str>,
    filed_uid: Option<u32>,
) {
    let a = derive(
        &Threads(state),
        state.net_conn(),
        addr,
        blob_ref,
        body,
        target_folder,
        state.authserv_id.as_deref(),
    );
    // Importance follows the latest INBOUND message, like the thread's
    // display fields — the user's own reply must not restate it. Scored
    // before the side effects touch the contact facts it reads, stored
    // after the arrival, which is what creates this reader's row.
    let verdict = match a.is_own {
        true => None,
        false => crate::importance::score_inbound(state, addr, &a.from, a.head, body),
    };
    effects::before_store(state.net_conn(), addr, &a, body.len());
    let held = store_arrival(state, addr, blob_ref, body, &a, fraud_verdict, filed_uid);
    if let Some((level, score)) = verdict {
        crate::importance::record_verdict(state, addr, &a.thread_id, level, score);
    }
    if !a.is_own {
        crate::ledger::record_delivery(state, addr, &a.message_id, body);
    }
    // remote images are fetched now, as the mail arrives, not when it is
    // read; mail in Junk or held as fraud is not fetched for
    if target_folder != "Junk" && !held {
        crate::image_prefetch::queue(state, addr, &a.message_id, &a.parsed);
    }
    // the user's rules, before the clients hear of the mail, so a rule
    // that archives it never shows it in the inbox
    let in_junk = target_folder == "Junk"
        || mailrs_mailbox_kevy::scope::bucket_of(a.category)
            == mailrs_mailbox_kevy::scope::Bucket::Junk;
    let actions = mailrs_intake::rules::matching(state.net_conn(), addr, &a, held, in_junk);
    crate::rules::apply(state, addr, &a.thread_id, &actions);
    // a sender kept to its newest few may now have one too many
    if !a.is_own && !held && !in_junk {
        crate::senders::after_delivery(state, addr, &a.from);
    }
    // held now, by this message or one before it: a follow-up to a held
    // conversation carries no verdict of its own
    let in_review = state
        .mailbox
        .get_thread_for_user(addr, &a.thread_id)
        .ok()
        .flatten()
        .is_some_and(|t| t.quarantined);
    effects::after_store(state.net_conn(), addr, &a, held, in_review);
}

/// The writes to this store. Returns whether the thread was held as fraud.
pub(crate) fn store_arrival(
    state: &Arc<FastcoreState>,
    addr: &str,
    blob_ref: &str,
    body: &[u8],
    a: &Arrival<'_>,
    fraud_verdict: Option<&str>,
    filed_uid: Option<u32>,
) -> bool {
    let bare = blob_ref.rsplit('/').next().unwrap_or(blob_ref);
    // This very file already stored for this user: the spool file is being
    // drained again after an attempt that stopped part way. Its uid and
    // the flags the user has set since stand; a second uid, a second
    // uidlist line or the message unread again would each be a duplicate.
    let prior = state
        .mailbox
        .user_message_facts(addr, &a.message_id)
        .ok()
        .flatten()
        .filter(|p| {
            mailrs_maildir::body_key(&p.blob_ref)
                .is_some_and(|known| Some(known) == mailrs_maildir::body_key(blob_ref))
        });
    let (uid, flags) = match &prior {
        Some(p) => (p.uid, p.flags),
        None => {
            let uid = assign_uid(state, addr, bare, &a.message_id, blob_ref, filed_uid);
            (uid, u32::from(a.is_own) * mailrs_mailbox::types::FLAG_SEEN)
        }
    };
    let unread = !a.is_own && flags & mailrs_mailbox::types::FLAG_SEEN == 0;
    // and where the file is now, which a client may have moved it from
    let blob_ref = prior.as_ref().map_or(blob_ref, |p| p.blob_ref.as_str());
    // The invitation, if this is one, read from the whole body at derive.
    let invite = &a.invite;
    if let Some(found) = invite {
        crate::invites::store(state, &a.message_id, found);
        crate::invites::file_event(state, addr, found, &a.message_id);
    }
    let wire = mailrs_core_api::method::message::MessageWire {
        id: 0,
        mailbox_id: 0,
        uid,
        blob_ref: blob_ref.to_string(),
        sender: a.from.clone(),
        recipients: a.to.clone(),
        subject: a.subject.clone(),
        date: a.date,
        internal_date: a.date,
        size: body.len() as u32,
        flags,
        message_id: a.message_id.clone(),
        in_reply_to: a.in_reply_to.clone(),
        sender_trust: a.sender_trust.clone(),
        invite_method: invite
            .as_ref()
            .map(|i| i.method.clone())
            .unwrap_or_default(),
        thread_id: a.thread_id.clone(),
        modseq: 0,
        user_address: addr.to_string(),
        attachments: Some(a.parsed.shown_attachment_count() as u32),
    };
    let root = &a.thread_id;
    write_message_row(state, addr, root, &a.message_id, a.date, blob_ref, &wire);
    // the category this recipient's copy was filed under, which a recount
    // of their row reads after an expunge, a split or a merge
    if let Err(e) = state
        .mailbox
        .set_message_category(addr, &a.message_id, a.category)
    {
        tracing::warn!(error = %e, %addr, %root, "drain ingest: the message's category was not stored");
    }

    // **The message row first, the arrival second.** Two of the membership
    // row's declared columns, `is_sender` and `sent_only`, are derived from
    // the aggregate index over the message rows of the thread; recording
    // the arrival before writing this message's row would count every
    // message without itself, and a reply the user sent would never reach
    // the Sent list.
    let arrival = mailrs_mailbox_kevy::MessageArrival {
        thread_id: root,
        user: addr,
        subject: &wire.subject,
        senders_csv: &wire.sender,
        latest_date: a.date,
        latest_preview: &a.preview,
        category: a.category,
        unread,
        is_own: a.is_own,
    };
    if let Err(e) = state.mailbox.record_message_arrival(&arrival) {
        tracing::warn!(error = %e, %addr, %root, "drain ingest: record_message_arrival failed");
    }
    // mail from somebody else brings the conversation out of the Trash,
    // or the purge would delete it unread with the rest
    if !a.is_own
        && let Err(e) = state.mailbox.restore_from_trash(addr, root)
    {
        tracing::warn!(error = %e, %addr, %root, "drain ingest: the Trash was not left");
    }
    crate::sections::record(state, addr, root, a.date, a.is_own, a.facts, &a.from);
    let held = hold_if_fraud(state, addr, root, &a.message_id, fraud_verdict);
    record_placement(state, addr, &a.message_id, fraud_verdict, &a.placement);
    // register this message's id → thread so future replies that cite it
    // (In-Reply-To / References) resolve into the same conversation.
    let _ = state
        .mailbox
        .set_thread_for_message_id(addr, &a.message_id, root);
    index_contents(
        state,
        addr,
        &a.message_id,
        a.body_text.as_deref(),
        &a.parsed,
    );
    held
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::tests::fresh_state;

    const MESSAGE: &[u8] = b"From: Alice <alice@example.com>\r\n\
To: bob@golia.jp\r\n\
Subject: Quarterly report\r\n\
Message-ID: <m1@example.com>\r\n\
Date: Tue, 5 Aug 2026 09:00:00 +0900\r\n\
Content-Type: text/plain; charset=utf-8\r\n\
\r\n\
Please review the attached figures before Friday. The numbers moved.\r\n";

    /// The line under the subject in every row of the conversation list.
    ///
    /// The drain — the path every received message takes — passed an
    /// empty string for it, so the most-read surface in the client had
    /// nothing to read. Only two paths ever wrote a real one: the
    /// outbound send, and an importer.
    #[test]
    fn a_received_message_leaves_a_preview_on_the_thread() {
        let state = fresh_state();
        ingest_delivered_file(&state, "bob@golia.jp", "m1.eml", MESSAGE, "INBOX", None);

        let row = state
            .mailbox
            .get_thread_for_user("bob@golia.jp", "m1@example.com")
            .expect("thread read")
            .expect("the thread exists");
        assert!(
            row.latest_preview
                .starts_with("Please review the attached figures"),
            "preview was {:?}",
            row.latest_preview
        );
    }

    /// An invitation carries `text/calendar`, and the row must say so.
    ///
    /// This is the assertion the defect hid behind. Extractor, parser,
    /// RSVP routes and web card were all built; the step that reads the
    /// calendar part out of an *arriving* message lived in the lane that
    /// stopped being built, so production ingested invitations and
    /// stored nothing about them. Nothing failed, because nothing asked.
    ///
    /// The fixture is the corpus's Outlook REQUEST — Exchange's shape,
    /// which is what a Teams invite arrives as.
    #[test]
    fn an_invitation_leaves_its_method_on_the_row_and_its_event_beside_it() {
        const OUTLOOK_REQUEST: &[u8] =
            include_bytes!("../../ical/tests/fixtures/itip/outlook/request.eml");
        let state = fresh_state();
        let user = "bob@golia.jp";
        ingest_delivered_file(&state, user, "invite.eml", OUTLOOK_REQUEST, "INBOX", None);

        let (mid, tid) = {
            let head =
                String::from_utf8_lossy(&OUTLOOK_REQUEST[..OUTLOOK_REQUEST.len().min(16_384)]);
            let mid = head
                .lines()
                .find_map(|l| l.strip_prefix("Message-ID:"))
                .expect("fixture has a Message-ID")
                .trim()
                .trim_start_matches('<')
                .trim_end_matches('>')
                .to_string();
            (mid.clone(), mid)
        };

        let rows = state
            .mailbox
            .list_thread_messages(user, &tid)
            .expect("read the thread");
        let wire: mailrs_core_api::method::message::MessageWire =
            serde_json::from_slice(rows.first().expect("the message is there"))
                .expect("the row is a MessageWire");
        assert_eq!(
            wire.invite_method, "REQUEST",
            "an invitation arrived and the row does not say so"
        );

        let payload = crate::invites::payload_json(&state, &mid)
            .expect("the event was stored beside the message");
        assert!(
            payload.contains("\"summary\""),
            "the stored payload is not a typed invite: {payload}"
        );
        // And the instant, resolved through the invite's own VTIMEZONE
        // at ingest. Without it a client has only a wall-clock string
        // and a zone name it cannot evaluate, and the web's answer to
        // that was to read the string as UTC — seven hours out for a
        // Pacific meeting read in Tokyo.
        assert!(
            payload.contains("\"dtstart_utc\":\""),
            "the stored payload has no resolved instant: {payload}"
        );
    }

    /// The same delivered file indexed again, as when the spool drain
    /// stopped after the store write and the spool file was drained once
    /// more: still one message with its first uid, and still read if the
    /// user had read it in between.
    #[test]
    fn indexing_the_same_file_again_changes_nothing_the_user_did() {
        let state = fresh_state();
        let user = "bob@golia.jp";
        ingest_delivered_file(&state, user, "m1.eml", MESSAGE, "INBOX", None);
        let first = state
            .mailbox
            .user_message_facts(user, "m1@example.com")
            .unwrap()
            .expect("the copy is stored");
        assert!(crate::routes::thread_actions::mark_thread_read_everywhere(
            &state,
            user,
            "m1@example.com"
        ));

        ingest_delivered_file(&state, user, "m1.eml", MESSAGE, "INBOX", None);

        let again = state
            .mailbox
            .user_message_facts(user, "m1@example.com")
            .unwrap()
            .unwrap();
        assert_eq!(again.uid, first.uid, "a second uid for the same file");
        assert_eq!(
            again.flags & mailrs_mailbox::types::FLAG_SEEN,
            mailrs_mailbox::types::FLAG_SEEN,
            "the message the user read is unread again"
        );
        let row = state
            .mailbox
            .get_thread_for_user(user, "m1@example.com")
            .unwrap()
            .unwrap();
        assert_eq!(row.count, 1, "the thread counts the file twice");
        assert_eq!(row.unread_count, 0, "the thread is unread again");

        // a different file with the same Message-ID is a second copy, as
        // before: it is not taken for this one
        ingest_delivered_file(&state, user, "m1-again.eml", MESSAGE, "INBOX", None);
        let other = state
            .mailbox
            .user_message_facts(user, "m1@example.com")
            .unwrap()
            .unwrap();
        assert_eq!(other.blob_ref, "m1-again.eml");
    }

    /// A reply the user writes into a thread somebody else started
    /// reaches the Sent axis.
    ///
    /// The production shape, and the one a fresh-thread test cannot
    /// see: the thread already exists with `is_sender` false, because
    /// the first message came from outside. If recording the arrival
    /// does not re-derive that column, the reply lands in its thread,
    /// shows the right sender, and never appears in Send — which is how
    /// this was found, by sending one and looking for it.
    #[test]
    fn a_reply_into_someone_elses_thread_reaches_the_sent_axis() {
        const INBOUND: &[u8] = b"From: Support <support@example.com>\r\n\
To: bob@golia.jp\r\n\
Subject: Your request\r\n\
Message-ID: <ticket1@example.com>\r\n\
Date: Tue, 5 Aug 2026 09:00:00 +0900\r\n\
\r\n\
we have reviewed it\r\n";
        const REPLY: &[u8] = b"From: Hao Li <bob@golia.jp>\r\n\
To: support@example.com\r\n\
Subject: RE: Your request\r\n\
Message-ID: <myreply@golia.jp>\r\n\
In-Reply-To: <ticket1@example.com>\r\n\
References: <ticket1@example.com>\r\n\
Date: Tue, 5 Aug 2026 10:00:00 +0900\r\n\
\r\n\
four days on, still blocked\r\n";
        let state = fresh_state();
        let user = "bob@golia.jp";
        ingest_delivered_file(&state, user, "ticket1.eml", INBOUND, "INBOX", None);
        ingest_delivered_file(&state, user, "myreply.eml", REPLY, "INBOX", None);

        let sent = state
            .mailbox
            .list_thread_ids_by_flag_via_table(user, "is_sender", 50, 0, None)
            .expect("read the sent axis");
        assert!(
            sent.contains(&"ticket1@example.com".to_string()),
            "the user replied in this thread and it is not on the Sent axis: {sent:?}"
        );
    }

    /// Mail from outside goes into the fact ledger with the sender's
    /// relationship counted; the reader's own reply does not.
    #[test]
    fn delivered_mail_is_recorded_in_the_ledger_and_own_mail_is_not() {
        const INBOUND: &[u8] = b"From: Support <support@vendor.example>\r\n\
To: bob@golia.jp\r\n\
Subject: Ledger check\r\n\
Message-ID: <ledger-in@vendor.example>\r\n\
Date: Mon, 4 Aug 2026 10:00:00 +0900\r\n\
\r\n\
see https://pay.vendor.example/invoice or https://pay-here.example/now\r\n";
        const OWN: &[u8] = b"From: Bob <bob@golia.jp>\r\n\
To: support@vendor.example\r\n\
Subject: RE: Ledger check\r\n\
Message-ID: <ledger-own@golia.jp>\r\n\
In-Reply-To: <ledger-in@vendor.example>\r\n\
Date: Tue, 5 Aug 2026 10:00:00 +0900\r\n\
\r\n\
thanks\r\n";
        let state = fresh_state();
        state.mailbox.ensure_ledger_tables().unwrap();
        let user = "bob@golia.jp";
        ingest_delivered_file(&state, user, "in.eml", INBOUND, "INBOX", None);
        ingest_delivered_file(&state, user, "own.eml", OWN, "INBOX", None);

        let from_vendor = state.mailbox.ledger_by_domain("vendor.example").unwrap();
        assert_eq!(from_vendor.len(), 1, "{from_vendor:?}");
        assert_eq!(from_vendor[0].1, user);
        // a link to another host gets a row; one to the sender's own domain
        // does not, the domain index already finds it
        let by_host = |h: &str| state.mailbox.ledger_by_link_host(h).unwrap().len();
        assert_eq!(by_host("pay-here.example"), 1);
        assert_eq!(by_host("pay.vendor.example"), 0);
        assert!(
            state
                .mailbox
                .ledger_by_domain("golia.jp")
                .unwrap()
                .is_empty()
        );
    }

    /// A reply that changes the subject is a new conversation, and the old
    /// one keeps its subject. The fallback after the subject rule used to
    /// name the ancestor's thread again through In-Reply-To.
    #[test]
    fn a_reply_that_changes_the_subject_starts_its_own_conversation() {
        const NEW_TOPIC: &[u8] = b"From: Alice <alice@example.com>\r\n\
To: bob@golia.jp\r\n\
Subject: Annual closing\r\n\
Message-ID: <m2@example.com>\r\n\
In-Reply-To: <m1@example.com>\r\n\
Date: Tue, 5 Aug 2026 10:00:00 +0900\r\n\
\r\n\
another matter\r\n";
        let state = fresh_state();
        let user = "bob@golia.jp";
        ingest_delivered_file(&state, user, "m1.eml", MESSAGE, "INBOX", None);
        ingest_delivered_file(&state, user, "m2.eml", NEW_TOPIC, "INBOX", None);

        let old = state
            .mailbox
            .get_thread_for_user(user, "m1@example.com")
            .expect("thread read")
            .expect("the first thread exists");
        assert_eq!(old.subject, "Quarterly report");
        assert!(
            state
                .mailbox
                .get_thread_for_user(user, "m2@example.com")
                .expect("thread read")
                .is_some(),
            "the new topic did not get a conversation of its own"
        );
    }

    /// And ordinary mail says nothing about calendars — otherwise the
    /// assertion above passes on a field that is simply always set.
    #[test]
    fn ordinary_mail_leaves_no_invite_method() {
        let state = fresh_state();
        let user = "bob@golia.jp";
        ingest_delivered_file(&state, user, "m1.eml", MESSAGE, "INBOX", None);
        let rows = state
            .mailbox
            .list_thread_messages(user, "m1@example.com")
            .expect("read the thread");
        let wire: mailrs_core_api::method::message::MessageWire =
            serde_json::from_slice(rows.first().expect("the message is there"))
                .expect("the row is a MessageWire");
        assert_eq!(
            wire.invite_method, "",
            "a plain message claimed to carry an invitation"
        );
    }

    // ── the fraud verdict, and the hold it implies ───────────────

    fn held_verdict() -> String {
        serde_json::json!({
            "rules_version": "2026-08-29.1",
            "score": 9.5,
            "quarantined": true,
            "layers": [],
        })
        .to_string()
    }

    /// The verdict the receiver formed is on the message afterwards.
    ///
    /// Without this the whole feature is a reader guarded on a field
    /// nobody writes: the screen renders on the verdict, the column
    /// hides the row, and both are satisfied by an absence.
    #[test]
    fn a_verdict_from_the_receiver_lands_on_the_message() {
        let state = fresh_state();
        let user = "bob@golia.jp";
        let json = held_verdict();
        ingest_delivered_file(&state, user, "m1.eml", MESSAGE, "INBOX", Some(&json));

        assert_eq!(
            state
                .mailbox
                .fraud_verdict("m1@example.com")
                .expect("read it back")
                .as_deref(),
            Some(json.as_str())
        );
    }

    /// A held verdict takes the conversation out of the list, and out
    /// of the count with it.
    #[test]
    fn a_held_verdict_takes_the_conversation_out_of_the_list() {
        let state = fresh_state();
        let user = "bob@golia.jp";
        ingest_delivered_file(
            &state,
            user,
            "m1.eml",
            MESSAGE,
            "INBOX",
            Some(&held_verdict()),
        );

        let (rows, total) = state
            .mailbox
            .list_threads_by_activity(
                user,
                &mailrs_mailbox_kevy::ListThreadsFilter::default(),
                0,
                50,
            )
            .expect("list");
        assert!(rows.is_empty(), "a held conversation was still listed");
        assert_eq!(total, 0, "the count still included a held conversation");
    }

    /// The negative case, so the two above cannot pass on a field that
    /// is always set or a list that is always empty: ordinary mail
    /// carries no verdict and stays where it was.
    #[test]
    fn ordinary_mail_carries_no_verdict_and_stays_listed() {
        let state = fresh_state();
        let user = "bob@golia.jp";
        ingest_delivered_file(&state, user, "m1.eml", MESSAGE, "INBOX", None);

        assert_eq!(state.mailbox.fraud_verdict("m1@example.com").unwrap(), None);
        let (rows, total) = state
            .mailbox
            .list_threads_by_activity(
                user,
                &mailrs_mailbox_kevy::ListThreadsFilter::default(),
                0,
                50,
            )
            .expect("list");
        assert_eq!(rows.len(), 1);
        assert_eq!(total, 1);
    }

    /// A verdict that does not hold is recorded and changes nothing
    /// else. Examining and hiding are two decisions, and an ingest
    /// that hid on any verdict at all would make `quarantined` a
    /// field nobody reads.
    #[test]
    fn a_recorded_but_unheld_verdict_leaves_the_list_alone() {
        let state = fresh_state();
        let user = "bob@golia.jp";
        let json = serde_json::json!({
            "rules_version": "2026-08-29.1",
            "score": 4.5,
            "quarantined": false,
            "layers": [],
        })
        .to_string();
        ingest_delivered_file(&state, user, "m1.eml", MESSAGE, "INBOX", Some(&json));

        assert!(
            state
                .mailbox
                .fraud_verdict("m1@example.com")
                .unwrap()
                .is_some()
        );
        let (rows, _) = state
            .mailbox
            .list_threads_by_activity(
                user,
                &mailrs_mailbox_kevy::ListThreadsFilter::default(),
                0,
                50,
            )
            .expect("list");
        assert_eq!(
            rows.len(),
            1,
            "a verdict that does not hold hid a conversation"
        );
    }
}
