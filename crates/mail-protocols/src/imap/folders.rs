//! IMAP folder management and subscriptions.

use mailrs_imap_proto::{format_no, format_ok};

use super::session::{State, no};
use crate::backend::Account;

/// Create a physical mailbox in the namespace shared by both stores.
pub(super) async fn create<A: Account>(session: &State<A>, tag: &str, name: &str) -> Vec<String> {
    let Some(account) = session.account() else {
        return vec![format_no(tag, "not authenticated")];
    };
    if invalid_name(name) {
        return vec![format_no(tag, "[CANNOT] invalid mailbox name")];
    }
    // The visible namespace also includes labels and virtual folders.
    let result = match account.mailbox(name).await {
        Ok(None) => account.create_folder(name).await,
        Ok(Some(_)) => Ok(false),
        Err(e) => Err(e),
    };
    vec![match result {
        Ok(true) => format_ok(tag, "CREATE completed"),
        Ok(false) => format_no(tag, "[ALREADYEXISTS] mailbox already exists"),
        Err(e) => no(tag, "CREATE", &e),
    }]
}

fn invalid_name(name: &str) -> bool {
    name.is_empty()
        || name.len() > 254
        || name
            .split('/')
            .any(|part| part.is_empty() || part.trim() != part || part.starts_with('.'))
        || name.contains('\\')
        || name.chars().any(char::is_control)
}

fn fixed_name(name: &str) -> bool {
    [
        "INBOX", "Sent", "Drafts", "Trash", "Spam", "Junk", "Archive", "All Mail", "Review",
    ]
    .iter()
    .any(|fixed| name.eq_ignore_ascii_case(fixed))
}

pub(super) async fn delete<A: Account>(session: &State<A>, tag: &str, name: &str) -> Vec<String> {
    let Some(account) = session.account() else {
        return vec![format_no(tag, "not authenticated")];
    };
    if fixed_name(name) {
        return fixed(session, tag);
    }
    let result = match account.mailbox(name).await {
        Ok(Some(folder)) => account.delete_folder(&folder).await,
        Ok(None) => Ok(false),
        Err(e) => Err(e),
    };
    vec![match result {
        Ok(true) => format_ok(tag, "DELETE completed"),
        Ok(false) => format_no(tag, "[NONEXISTENT] no such mailbox"),
        Err(e) => no(tag, "DELETE", &e),
    }]
}

/// System and virtual folders are managed by the account. Physical folders
/// may be renamed by stores that can preserve the identities of their children.
pub(super) async fn rename<A: Account>(
    session: &State<A>,
    tag: &str,
    from: &str,
    to: &str,
) -> Vec<String> {
    let Some(account) = session.account() else {
        return vec![format_no(tag, "not authenticated")];
    };
    if fixed_name(from) || fixed_name(to) {
        return fixed(session, tag);
    }
    if invalid_name(to) || from.is_empty() {
        return vec![format_no(tag, "[CANNOT] invalid mailbox name")];
    }
    vec![match account.rename_folder(from, to).await {
        Ok(true) => format_ok(tag, "RENAME completed"),
        Ok(false) => format_no(tag, "[NONEXISTENT] no such mailbox"),
        Err(e) => no(tag, "RENAME", &e),
    }]
}

/// DELETE and RENAME (RFC 5530 `CANNOT`).
pub(super) fn fixed<A: Account>(session: &State<A>, tag: &str) -> Vec<String> {
    match session.account() {
        Some(_) => vec![format_no(
            tag,
            "[CANNOT] folders cannot be deleted or renamed",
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
