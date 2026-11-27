//! Serialize changes to the Maildir namespace and publish a whole tree rename
//! with a single replacement of the account's folder catalog.
use std::fs::File;
use std::io::{ErrorKind, Write};
use std::path::{Path, PathBuf};

use mailrs_mail_protocols::backend::{Error, Result};

use super::real::RealAccount;
use crate::imap::backend::{
    self,
    catalog::{Catalog, Folder, MAPPED_MARKER},
};

impl RealAccount {
    fn lock_home(&self) -> Result<(PathBuf, File)> {
        let relative = mailrs_intake::maildir::mailbox_dir("", &self.user)
            .ok_or_else(|| Error::Store("invalid mailbox address".into()))?;
        let home = self.maildir_root.join(relative);
        // An account may be receiving its first message. Its storage root
        // must already be available before creating the account's Maildir.
        if !home.try_exists()? {
            std::fs::read_dir(&self.maildir_root)?;
        }
        mailrs_maildir::Maildir::create(&home)?;
        let lock = File::open(&home)?;
        lock.lock()?;
        Ok((home, lock))
    }

    /// Provision the physical destinations advertised to mail clients, preserving
    /// existing folder names, contents and UID generations.
    pub(super) fn ensure_default_folders(&self) -> Result<()> {
        let marker = format!("mailrs:user:{}:imap:standard_folders", self.user);
        let store = self.state.mailbox.store_ref();
        let initialized = store
            .get(marker.as_bytes())
            .map_err(std::io::Error::other)?
            .is_some();
        let folders = backend::try_list_mailboxes_in(&self.maildir_root, &self.user)?;
        // Trash is a conversation view and already exists for every account.
        let missing: Vec<_> = ["Sent", "Drafts", "Junk"]
            .into_iter()
            .filter(|name| !folders.iter().any(|m| m.name.eq_ignore_ascii_case(name)))
            .collect();
        if initialized && !missing.is_empty() {
            return Err(Error::Store(format!(
                "missing standard folders: {}",
                missing.join(", ")
            )));
        }
        if missing.is_empty() {
            if !initialized {
                store
                    .set(marker.as_bytes(), b"1")
                    .map_err(std::io::Error::other)?;
            }
            return Ok(());
        }

        let counter = mailrs_mailbox_kevy::keys::user_next_uid(&self.user);
        let indexed = self
            .state
            .mailbox
            .store_ref()
            .get(counter.as_bytes())
            .map_err(std::io::Error::other)?
            .is_some();
        let (home, lock) = if indexed {
            // A missing inbox for an established account is a storage failure.
            let inbox = folders
                .iter()
                .find(|m| m.name == "INBOX")
                .ok_or_else(|| Error::Store("missing INBOX".into()))?;
            let lock = File::open(&inbox.path)?;
            lock.lock()?;
            mailrs_maildir::Maildir::open(&inbox.path).check_delivery_directories()?;
            (inbox.path.clone(), lock)
        } else {
            self.lock_home()?
        };
        for name in missing {
            self.create_folder_locked(name, &home, &lock)?;
        }
        store
            .set(marker.as_bytes(), b"1")
            .map_err(std::io::Error::other)?;
        Ok(())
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

    /// Resolve a Sieve destination under the same namespace lock as IMAP CREATE
    /// and RENAME. Two spellings of a newly filed folder share its first Maildir.
    pub(crate) fn fileinto_folder(&self, name: &str) -> Result<String> {
        use mailrs_intake::maildir::{imap_subfolder, maildir_subfolder};
        let (home, lock) = self.lock_home()?;
        let boxes = backend::try_list_mailboxes_in(&self.maildir_root, &self.user)?;
        let physical = |m: &backend::MailboxInfo| {
            m.path
                .file_name()
                .and_then(|p| p.to_str())
                .map(str::to_owned)
        };
        if let Some(dir) = boxes
            .iter()
            .filter(|m| m.path != home)
            .find(|m| m.name.eq_ignore_ascii_case(name))
            .and_then(physical)
        {
            return Ok(dir);
        }

        let legacy = maildir_subfolder(name);
        if legacy == "." || legacy == ".." || legacy.starts_with("..mailrs-h-") {
            return Err(Error::Refused("[CANNOT] invalid delivery folder".into()));
        }
        let canonical = imap_subfolder(name);
        let catalog = Catalog::load(&home)?;
        if catalog
            .folders
            .keys()
            .any(|dir| dir.eq_ignore_ascii_case(&legacy) || dir.eq_ignore_ascii_case(&canonical))
        {
            // The old physical name now belongs to a renamed mailbox.
            self.create_folder_locked(name, &home, &lock)?;
            return self
                .mailbox(name)?
                .as_ref()
                .and_then(physical)
                .ok_or_else(|| Error::Store("missing newly created delivery folder".into()));
        }

        // Older Sieve rules store Work/Client in .Work.Client until an
        // explicit hierarchical IMAP folder exists. Preserve its actual case.
        if let Some(dir) = boxes
            .iter()
            .filter(|m| m.path != home)
            .filter_map(physical)
            .find(|dir| dir.eq_ignore_ascii_case(&legacy))
        {
            return Ok(dir);
        }
        mailrs_maildir::Maildir::create(home.join(&legacy))?;
        Ok(legacy)
    }

    pub(crate) fn create_folder(&self, name: &str) -> Result<bool> {
        let (home, lock) = self.lock_home()?;
        self.create_folder_locked(name, &home, &lock)
    }

    fn create_folder_locked(&self, name: &str, home: &Path, lock: &File) -> Result<bool> {
        if self.mailbox(name)?.is_some() {
            return Ok(false);
        }
        let mut catalog = Catalog::load(home)?;
        let staging = tempfile::Builder::new()
            .prefix("imap-create-")
            .tempdir_in(home)?;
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
            catalog.save(home)?;
        }
        Ok(true)
    }
}
