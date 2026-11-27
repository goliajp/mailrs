//! IMAP folder management and subscriptions.

use mailrs_imap_proto::{format_no, format_ok};

use super::session::{State, no};
use crate::backend::Account;

/// CREATE, DELETE and RENAME (RFC 5530 `CANNOT`).
pub(super) fn fixed<A: Account>(session: &State<A>, tag: &str) -> Vec<String> {
    match session.account() {
        Some(_) => vec![format_no(
            tag,
            "[CANNOT] folders cannot be created, deleted or renamed",
        )],
        None => vec![format_no(tag, "not authenticated")],
    }
}

/// Set the subscription using the mailbox’s canonical name.
pub(super) async fn subscription<A: Account>(
    session: &State<A>,
    tag: &str,
    mailbox: &str,
    verb: &str,
) -> Vec<String> {
    let Some(account) = session.account() else {
        return vec![format_no(tag, "not authenticated")];
    };
    match account.mailbox(mailbox).await {
        Ok(Some(folder)) => match account
            .set_subscribed(account.mailbox_name(&folder), verb == "SUBSCRIBE")
            .await
        {
            Ok(()) => vec![format_ok(tag, &format!("{verb} completed"))],
            Err(e) => vec![no(tag, verb, &e)],
        },
        Ok(None) => vec![format_no(tag, "[NONEXISTENT] no such mailbox")],
        Err(e) => vec![no(tag, verb, &e)],
    }
}
