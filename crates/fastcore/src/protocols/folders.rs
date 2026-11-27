//! Serialize changes to the Maildir namespace and publish a whole tree rename
//! with a single replacement of the account's folder catalog.
use std::fs::File;
use std::io::{ErrorKind, Write};
use std::path::PathBuf;

use mailrs_mail_protocols::backend::{Error, Result};

use super::real::RealAccount;
use crate::imap::backend::{
    self,
    catalog::{Catalog, Folder, MAPPED_MARKER},
};

impl RealAccount {
    fn lock_home(&self) -> Result<(PathBuf, File)> {
        let inbox = self
            .mailbox("INBOX")?
            .ok_or_else(|| Error::Store("missing INBOX".into()))?;
        mailrs_maildir::Maildir::create(&inbox.path)?;
        let lock = File::open(&inbox.path)?;
        lock.lock()?;
        Ok((inbox.path, lock))
    }

    pub(crate) fn rename_folder(&self, from: &str, to: &str) -> Result<bool> {
        let (home, _lock) = self.lock_home()?;
        let boxes = backend::try_list_mailboxes_in(&self.maildir_root, &self.user)?;
        let rows = boxes
            .iter()
            .enumerate()
            .map(|(index, m)| (index, m.name.clone()))
            .collect::<Vec<_>>();
        let changes = mailrs_mailbox::hierarchy::rename(&rows, from, to)
            .map_err(|why| Error::Refused(format!("[CANNOT] {why}")))?;
        if changes.is_empty() {
            return Ok(false);
        }
        let mut catalog = Catalog::load(&home)?;
        for (index, name) in changes {
            let m = &boxes[index];
            catalog.generation = catalog.generation.max(self.uidvalidity(m)?);
            let component = m
                .path
                .file_name()
                .and_then(|n| n.to_str())
                .ok_or_else(|| Error::Store("invalid Maildir name".into()))?;
            catalog.folders.insert(
                component.to_owned(),
                Folder {
                    name,
                    state_name: m.state_name.clone(),
                },
            );
        }
        catalog.save(&home)?;
        Ok(true)
    }

    pub(crate) fn create_folder(&self, name: &str) -> Result<bool> {
        let (home, lock) = self.lock_home()?;
        if self.mailbox(name)?.is_some() {
            return Ok(false);
        }
        let mut catalog = Catalog::load(&home)?;
        let staging = tempfile::Builder::new()
            .prefix("imap-create-")
            .tempdir_in(&home)?;
        mailrs_maildir::Maildir::create(staging.path())?;
        let canonical = mailrs_intake::maildir::imap_subfolder(name);
        let mapped = catalog
            .folders
            .keys()
            .any(|dir| dir.eq_ignore_ascii_case(&canonical));
        let component = if !mapped {
            if name.contains('/') {
                let mut marker = File::create(
                    staging
                        .path()
                        .join(mailrs_intake::maildir::HIERARCHY_MARKER),
                )?;
                marker.write_all(name.as_bytes())?;
                marker.sync_all()?;
            }
            canonical
        } else {
            File::create(staging.path().join(MAPPED_MARKER))?.sync_all()?;
            // Reusing a name cannot reuse the previous mailbox’s physical files or protocol state.
            format!(
                "..mailrs-h-id-{}",
                staging.path().file_name().unwrap().to_string_lossy()
            )
        };
        let dest = home.join(&component);
        match dest.symlink_metadata() {
            Ok(_) => return Err(Error::Refused("[CANNOT] mailbox name unavailable".into())),
            Err(e) if e.kind() == ErrorKind::NotFound => {}
            Err(e) => return Err(e.into()),
        }
        File::open(staging.path())?.sync_all()?;
        let minimum = catalog
            .generation
            .checked_add(1)
            .ok_or_else(|| Error::Store("IMAP UIDVALIDITY exhausted".into()))?;
        let state_name = if mapped { component.as_str() } else { name };
        let validity = backend::generation(&self.state, &self.user, state_name, true, minimum)?;
        if mapped {
            catalog.generation = validity;
            catalog.folders.insert(
                component.clone(),
                Folder {
                    name: name.into(),
                    state_name: component.clone(),
                },
            );
        }
        std::fs::rename(staging.path(), dest)?;
        lock.sync_all()?;
        // A crash before manifest publication leaves only an undiscoverable,
        // empty directory. Every published entry has its durable Maildir.
        if mapped {
            catalog.save(&home)?;
        }
        Ok(true)
    }
}
