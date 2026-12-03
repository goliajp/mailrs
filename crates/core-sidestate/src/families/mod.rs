//! One module per side-state family; every handler is generic over
//! `S: crate::NetKevy` so both cores mount the same code.

pub mod account_names;
pub mod account_purge;
pub mod admin_state;
pub mod audit;
pub mod audit_chain;
pub mod burner_released;
pub mod calendar_events;
pub mod calendar_feeds;
pub mod callback_numbers;
pub mod contact_cards;
pub mod contact_sent;
pub mod contacts;
pub mod correspondent;
pub mod dav_store;
pub mod devices;
pub mod dkim_signers;
pub mod domain_first;
pub mod domain_history;
pub mod draft_store;
pub mod egress;
pub mod email_groups;
pub mod forwarding;
pub mod fraud_hits;
pub mod group_purge;
pub mod identity_link;
pub mod image_prefetch;
pub mod imap_import;
pub mod inline_images;
pub mod junk_corrections;
pub mod live_events;
pub mod local_forward;
pub mod mailbox_overrides;
pub mod masked_email;
pub mod mock;
pub mod notify;
pub mod ops_alerts;
pub mod outbound;
pub mod owner_notices;
pub mod password_clear;
pub mod payment_accounts;
pub mod permission_groups;
pub mod prefs;
pub mod push_devices;
pub mod quota_limits;
pub mod recall_notices;
pub mod reply_rotation;
pub mod reports;
pub mod rule_triggers;
pub mod rules;
pub mod saved_searches;
pub mod screening;
pub mod sectioned_inbox;
pub mod send;
pub mod send_as;
pub mod send_read;
pub mod sender_lists;
pub mod sender_rules;
pub mod shared_inbox;
pub mod site_landing;
pub mod submitted;
pub mod suppression;
pub mod swipe;
pub mod unified_push;
pub mod uploads;
pub mod usage_drift;
pub mod vacation;
pub mod webhook_events;
pub mod webhook_outbox;
pub mod webhooks;

/// Readers must see either the previous set or its complete replacement.
fn replace_set(
    conn: &mut kevy_client::Connection,
    key: &[u8],
    members: &[&[u8]],
) -> kevy_client::KevyResult<()> {
    if members.is_empty() {
        conn.del(&[key])?;
        return Ok(());
    }
    if let kevy_client::Connection::Embedded(store) = conn {
        return store.atomic_all_shards(|ctx| {
            ctx.del(&[key]);
            ctx.sadd(key, members)?;
            Ok(())
        });
    }
    let mut insert = vec![b"SADD".as_slice(), key];
    insert.extend_from_slice(members);
    let mut tx = conn.multi()?;
    tx.queue(&[b"DEL", key])?;
    tx.queue(&insert)?;
    let mut replies = tx.exec_typed()?;
    replies.next_int()?;
    replies.next_int()?;
    Ok(())
}
