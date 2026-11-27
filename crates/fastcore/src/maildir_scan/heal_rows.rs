//! Healing the per-user membership row from what is on disk.
//!
//! Creates the thread aggregate for mail that arrived with no row at all,
//! and repairs a stale `activity` or a `senders_csv` that names the user
//! without the `is_sender` flag derived from it — which is how a thread
//! the user had replied in stayed out of Sent.
//!
//! Every write here is conditional and the closure reports whether
//! anything changed. It used to `zadd` a legacy index and bump its counter
//! unconditionally, so a fully healed mailbox logged `sent_added=255
//! created=0` every 31 seconds forever.

use super::heal_create::{MailboxState, create_thread};
use std::sync::Arc;

use super::scan::MailFile;
use crate::FastcoreState;

/// Returns `(rows_healed, created)`.
pub(crate) fn heal_membership_rows(
    state: &Arc<FastcoreState>,
    user: &str,
    by_root: &std::collections::HashMap<String, Vec<&MailFile>>,
) -> (u32, u32) {
    // ── Sent-index backfill ──────────────────────────────────────
    //
    // The historical migration derived senders_csv from monolith's
    // sent_count aggregate, which false-negatives on many threads the
    // user actually sent messages to (only 22 of ~200 sent messages
    // were picked up on lihao@golia.jp). Walk every thread bucket and,
    // if any of its maildir files has From: == user, add the thread's
    // fastcore tid to `mailrs:user:<u>:threads:sent` scored by the
    // latest sent message's date. Idempotent: zadd overwrites the
    // score for a tid that's already there.
    let mut rows_healed = 0u32;
    let mut created = 0u32;
    let mailbox = MailboxState {
        // Once for the sweep: reading it per message would reparse the whole
        // file per message, and this runs over thirty thousand of them.
        uids: crate::uidlist::load(user),
        // Once for the sweep, like the uidlist: the map is one small file and
        // every message in the mailbox is about to be asked about it.
        kw: crate::keywords::load(user),
        // And the decisions a bit cannot hold — snooze times and verdicts.
        log: crate::threadstate::load(user),
    };
    for (root, bucket) in by_root {
        let sent_here: Vec<&&MailFile> = bucket
            .iter()
            .filter(|m| mailrs_mailbox::sent_copy::sent_by(&m.from, &m.filename, user))
            .collect();
        let is_sender_thread = !sent_here.is_empty();
        let thread_key = mailrs_mailbox_kevy::keys::thread(root);
        let tu_key = mailrs_mailbox_kevy::keys::thread_user(user, root);
        // A shared thread may already exist when this mailbox is rebuilt.
        // Both the shared record and the owner's membership must exist.
        let exists = state
            .mailbox
            .store_ref()
            .hexists(
                thread_key.as_bytes(),
                mailrs_mailbox_kevy::keys::THREAD_EXISTS_FIELD,
            )
            .and_then(|shared| {
                if shared {
                    state.mailbox.store_ref().hexists(tu_key.as_bytes(), b"tid")
                } else {
                    Ok(false)
                }
            });
        let exists = match exists {
            Ok(exists) => exists,
            Err(error) => {
                tracing::warn!(%user, %root, %error, "self-heal: cannot read thread membership");
                continue;
            }
        };
        if !exists {
            create_thread(state, user, root, bucket, &mailbox);
            created += 1;
        }
        if !is_sender_thread {
            // Inbound-only thread — created (or already existed), but
            // the user isn't a sender, so the Sent axis below does not
            // apply to it.
            continue;
        }
        // Heal the aggregate's own latest_date when the stored one is
        // stale or zero (a hash written back when parse_rfc5322_date
        // fed 0), so the row stops sinking to the bottom of the list.
        //
        // Display-date semantics (2026-07-18): the row follows the last
        // INBOUND message, so the heal must not treat the user's own
        // sent copy as newer truth — that exact write undid the
        // backfill repair every 30 s. Sent-only threads keep the plain
        // max.
        // Only the inbound messages **in this scan window**, which is
        // not the same as the thread's inbound messages: the sweep is
        // incremental, so a thread whose only recent file is the user's
        // own reply arrives here with every inbound message out of
        // view.
        //
        // This used to fall back to the plain max when the filter came
        // up empty, on the reasoning that a sent-only thread still
        // needs a date. The fallback cannot tell "this thread is
        // sent-only" from "this window only saw my own message", and
        // for the second case it did exactly what the display rule
        // forbids: it re-dated the conversation to the user's own reply
        // and moved it to the top of Inbox, every sweep, undoing the
        // repair each time (2026-08-12).
        //
        // `None` now means "no inbound evidence here" and the decision
        // moves inside the closure, where the thread's own counters can
        // answer whether it is genuinely sent-only.
        let inbound_max = bucket
            .iter()
            .filter(|m| !mailrs_mailbox::sent_copy::sent_by(&m.from, &m.filename, user))
            .map(|m| m.date)
            .max();
        let window_max = bucket.iter().map(|m| m.date).max().unwrap_or(0);
        // Every write below is conditional, and the closure reports
        // whether it actually changed anything. A self-heal that
        // re-does its work every cycle is a busy-wait, not a heal: this
        // loop used to zadd the sent zset and bump `sent_added`
        // unconditionally, so a fully-healed mailbox still logged
        // `sent_added=255 created=0` every 31 s forever (2026-07-19).
        let mut reader_raise = None;
        let changed = state
            .mailbox
            .store_ref()
            .atomic(|ctx| {
                let mut changed = false;
                let stored_latest = ctx
                    .hget(thread_key.as_bytes(), b"latest_date")?
                    .and_then(|v| String::from_utf8(v).ok())
                    .and_then(|s| s.parse::<i64>().ok())
                    .unwrap_or(0);
                let count = read_i64(ctx, &thread_key, b"count")?;
                let sent = read_i64(ctx, &thread_key, b"sent_count")?;
                let raised = healed_date(inbound_max, window_max, stored_latest, count, sent);
                if let Some(agg_latest) = raised {
                    ctx.hset(
                        thread_key.as_bytes(),
                        &[(b"latest_date" as &[u8], agg_latest.to_string().as_bytes())],
                    )?;
                    changed = true;
                }
                // The reader's own `activity`, which every axis sorts on,
                // against their row rather than the shared hash: the
                // files are theirs, the hash's date is whoever's mail
                // came last.
                let mine = read_i64(ctx, &tu_key, b"activity")?;
                reader_raise = healed_date(inbound_max, window_max, mine, count, sent);
                // Merge user into the thread's senders_csv so future
                // upsert_thread invocations (mark_read etc.) don't drop
                // sent-index membership.
                let cur_csv = ctx
                    .hget(thread_key.as_bytes(), b"senders_csv")?
                    .and_then(|v| String::from_utf8(v).ok())
                    .unwrap_or_default();
                if !mailrs_mailbox_kevy::senders_csv_contains_user(&cur_csv, user) {
                    let new_csv = if cur_csv.is_empty() {
                        user.to_string()
                    } else {
                        format!("{cur_csv}, {user}")
                    };
                    ctx.hset(
                        thread_key.as_bytes(),
                        &[(b"senders_csv" as &[u8], new_csv.as_bytes())],
                    )?;
                    // `is_sender` is derived from senders_csv, and the
                    // Sent axis keys on it. Writing the CSV without the
                    // flag is how a thread stayed out of Sent while the
                    // hash said the user had written in it — the defect
                    // the zadd here used to paper over.
                    mailrs_mailbox_kevy::hset_membership(
                        ctx,
                        tu_key.as_bytes(),
                        &[(b"is_sender", b"1")],
                    )?;
                    changed = true;
                }
                Ok(changed)
            })
            .unwrap_or(false);
        let raised_mine = reader_raise.is_some_and(|d| {
            state
                .mailbox
                .set_thread_display_date(user, root, d)
                .unwrap_or(false)
        });
        if changed || raised_mine {
            rows_healed += 1;
        }
    }
    if rows_healed > 0 || created > 0 {
        tracing::info!(
            %user, rows_healed, created,
            "self-heal (maildir): membership rows"
        );
    }
    (rows_healed, created)
}

/// One numeric field of a hash, or 0 when it is absent or unparseable.
fn read_i64(
    ctx: &mut kevy_embedded::AtomicCtx<'_>,
    key: &str,
    field: &[u8],
) -> Result<i64, kevy_embedded::KevyError> {
    Ok(ctx
        .hget(key.as_bytes(), field)?
        .and_then(|v| String::from_utf8(v).ok())
        .and_then(|s| s.parse::<i64>().ok())
        .unwrap_or(0))
}

/// The date this sweep should write, or `None` to leave it alone.
///
/// `inbound_max` is the newest message in **this scan window** that the
/// user did not send — not the thread's newest inbound message, because
/// the sweep is incremental and a window can hold only the user's own
/// reply.
///
/// The rule the whole codebase holds to is that a conversation's row
/// follows its last inbound message. This sweep may only ever raise a
/// date, so its job is to notice an inbound message the row has not
/// caught up with; it must never volunteer the user's own send as that
/// evidence. A thread that genuinely has nothing but the user's own
/// messages is the one exception, and its counters say so.
fn healed_date(
    inbound_max: Option<i64>,
    window_max: i64,
    stored: i64,
    count: i64,
    sent_count: i64,
) -> Option<i64> {
    let sent_only = count > 0 && sent_count >= count;
    let candidate = match inbound_max {
        Some(d) => d,
        None if sent_only => window_max,
        // No inbound message in view and the thread has inbound mail in
        // it somewhere: this window cannot say what the date should be.
        None => return None,
    };
    if candidate > stored {
        Some(candidate)
    } else {
        None
    }
}

#[cfg(test)]
mod tests {
    use super::healed_date;

    /// The bug, in the shape it was reported: a reply lands, the next
    /// incremental sweep sees only that one file, and the fallback
    /// re-dated the whole conversation to it — every 30 seconds, undoing
    /// each repair.
    #[test]
    fn a_window_holding_only_my_own_reply_leaves_the_date_alone() {
        // 4 messages, 2 of them mine, so the thread is not sent-only.
        assert_eq!(healed_date(None, 1_786_541_659, 1_786_376_013, 4, 2), None);
    }

    #[test]
    fn an_inbound_message_the_row_has_not_caught_up_with_still_raises() {
        assert_eq!(
            healed_date(Some(1_786_541_659), 1_786_541_659, 1_786_376_013, 4, 2),
            Some(1_786_541_659)
        );
    }

    #[test]
    fn a_thread_of_nothing_but_my_own_sends_keeps_using_its_own_date() {
        assert_eq!(healed_date(None, 900, 100, 3, 3), Some(900));
    }

    #[test]
    fn a_date_already_current_is_not_rewritten() {
        assert_eq!(healed_date(Some(900), 900, 900, 4, 1), None);
        assert_eq!(healed_date(Some(100), 900, 900, 4, 1), None);
    }

    /// `count == 0` is a row whose messages were never indexed. That is
    /// missing information, not proof of a sent-only thread.
    #[test]
    fn a_countless_row_is_not_treated_as_sent_only() {
        assert_eq!(healed_date(None, 900, 100, 0, 0), None);
    }
}
