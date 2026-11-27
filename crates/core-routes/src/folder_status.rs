//! Folder counts from the same account views as IMAP LIST and STATUS.
use mailrs_core_api::method::mailbox::FolderStatus;
use mailrs_mail_protocols::backend::{Account, Result};

pub async fn list<A: Account>(account: &A) -> Result<Vec<(A::Mailbox, FolderStatus)>> {
    let mut folders = Vec::new();
    for name in account.mailbox_names().await? {
        // A folder may have been renamed since LIST.
        let Some(folder) = account.mailbox(&name).await? else {
            continue;
        };
        let selected = account.select(&folder).await?;
        folders.push((
            folder,
            FolderStatus {
                name,
                total: selected.messages.len(),
                unseen: selected.unseen(),
                uidnext: selected.uidnext,
            },
        ));
    }
    Ok(folders)
}
