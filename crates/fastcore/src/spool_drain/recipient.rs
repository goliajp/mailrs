//! A copy that reached one of this core's mailboxes is indexed here; the
//! report hooks, sieve and the maildir write before it are shared
//! (`mailrs_intake`).

use mailrs_intake::Core;

use super::core::Fastcore;

impl Core for Fastcore {
    fn fileinto_subfolder(&self, addr: &str, name: &str) -> std::io::Result<String> {
        use mailrs_intake::maildir::{
            hierarchy_name, imap_subfolder, mailbox_dir, maildir_subfolder,
        };
        let base = mailbox_dir(&self.maildir_root, addr)
            .ok_or_else(|| std::io::Error::other("invalid mailbox address"))?;
        let catalog = crate::imap::backend::catalog::Catalog::load(&base)?;
        if let Some((physical, _)) = catalog
            .folders
            .iter()
            .find(|(_, folder)| folder.name.eq_ignore_ascii_case(name))
        {
            // Do not let delivery create an empty replacement for a missing
            // directory whose old messages the catalog still describes.
            if !base.join(physical).join("new").metadata()?.is_dir() {
                return Err(std::io::Error::other("delivery folder is unavailable"));
            }
            return Ok(physical.clone());
        }
        let legacy = maildir_subfolder(name);
        let canonical = imap_subfolder(name);
        if catalog
            .folders
            .keys()
            .any(|dir| dir.eq_ignore_ascii_case(&legacy) || dir.eq_ignore_ascii_case(&canonical))
        {
            // Its old physical name now belongs to the renamed mailbox.
            let account = crate::protocols::real::RealAccount {
                state: self.state.clone(),
                user: addr.into(),
                maildir_root: self.maildir_root.clone().into(),
            };
            account.create_folder(name).map_err(std::io::Error::other)?;
            return account
                .mailbox(name)
                .map_err(std::io::Error::other)?
                .and_then(|m| m.path.file_name()?.to_str().map(str::to_owned))
                .ok_or_else(|| std::io::Error::other("delivery folder changed during creation"));
        }
        if name.contains('/') && hierarchy_name(&base.join(&canonical))?.is_some() {
            return Ok(canonical);
        }
        // A Sieve script may already have filed years of mail in .Parent.Child.
        Ok(legacy)
    }

    fn net_conn(&self) -> Option<kevy_client::Connection> {
        self.state.net_conn()
    }

    /// Always taken: a write this store cannot make is logged where it
    /// happens, and the maildir self-heal indexes the file later.
    fn ingest(
        &self,
        addr: &str,
        blob_ref: &str,
        body: &[u8],
        folder: &str,
        fraud_verdict: Option<&str>,
    ) -> bool {
        crate::ingest_delivered_file(&self.state, addr, blob_ref, body, folder, fraud_verdict);
        true
    }

    fn tag_shared(
        &self,
        addr: &str,
        message_id: &str,
        tag: &str,
        assignee: &str,
    ) -> Option<String> {
        let mailbox = &self.state.mailbox;
        let tid = mailbox
            .thread_for_message_id(addr, message_id)
            .ok()
            .flatten()?;
        match mailbox.set_shared_copy(addr, &tid, tag, assignee) {
            Ok(()) => Some(tid),
            Err(e) => {
                tracing::warn!(%addr, %tag, error = %e, "team inbox: copy not tagged");
                None
            }
        }
    }

    fn may_send_as(&self, user: &str, from: &str) -> bool {
        crate::routes::may_send_as_blocking(&self.state, user, from)
    }

    fn file_submitted(
        &self,
        user: &str,
        body: &[u8],
        recipients: &[String],
    ) -> std::io::Result<()> {
        let store = crate::sent::Store(self.state.clone());
        mailrs_intake::sent::file_submitted(&store, user, body, recipients).map(|_| ())
    }
}
