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

fn check_maildir(path: &Path) -> std::io::Result<()> {
    mailrs_maildir::Maildir::open(path).check_delivery_directories()?;
    std::fs::read_dir(path.join("tmp"))?;
    Ok(())
}

impl RealAccount {
    pub(crate) fn mailbox_path(&self) -> Result<PathBuf> {
        let relative = mailrs_intake::maildir::mailbox_dir("", &self.user)
            .ok_or_else(|| Error::Store("invalid mailbox address".into()))?;
        Ok(self.maildir_root.join(relative))
    }

    fn lock_account_directory(&self) -> Result<(PathBuf, File)> {
        let home = self.mailbox_path()?;
        let established = backend::has_maildir_history(&self.state, &self.user)?;
        if !established && !home.try_exists()? {
            // Create only the domain and account, never an offline storage root.
            for path in [home.parent().expect("account has a domain"), &home] {
                match std::fs::create_dir(path) {
                    Ok(()) => {}
                    Err(e) if e.kind() == ErrorKind::AlreadyExists => {}
                    Err(e) => return Err(e.into()),
                }
            }
        }
        let lock = File::open(&home)?;
        lock.lock()?;
        if established {
            check_maildir(&home)?;
        } else {
            mailrs_maildir::Maildir::create(&home)?;
        }
        Ok((home, lock))
    }

    pub(super) fn lock_home(&self) -> Result<(PathBuf, File)> {
        let (home, lock) = self.lock_account_directory()?;
        self.finish_folder_deletion(&home)?;
        Ok((home, lock))
    }

    pub(crate) fn open_inbox(&self) -> Result<mailrs_maildir::Maildir> {
        let home = self.mailbox_path()?;
        match check_maildir(&home) {
            Ok(()) => Ok(mailrs_maildir::Maildir::open(home)),
            Err(error) if error.kind() == ErrorKind::NotFound => {
                let (home, _lock) = self.lock_home()?;
                Ok(mailrs_maildir::Maildir::open(home))
            }
            Err(error) => Err(error.into()),
        }
    }

    /// Provision the physical destinations advertised to mail clients, preserving
    /// existing folder names, contents and UID generations.
    pub(super) fn ensure_default_folders(&self) -> Result<()> {
        let (home, lock) = self.lock_account_directory()?;
        crate::uidlist::restore_imap_cache(&self.state, &self.user, &home)?;
        let cleanup = self.finish_folder_deletion(&home);
        let marker = backend::standard_folder_marker(&self.user);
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
        if initialized {
            if missing.is_empty() {
                // A detached personal folder may be waiting for another copy's
                // storage. Existing folders can still be read; namespace writes
                // take lock_home and must finish the pending deletion first.
                if let Err(error) = cleanup {
                    tracing::warn!(user = %self.user, %error, "folder deletion still pending at login");
                }
                return Ok(());
            }
            return Err(Error::Store(format!(
                "missing standard folders: {}",
                missing.join(", ")
            )));
        }

        cleanup?;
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
            check_maildir(&m.path)?;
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
    pub(crate) fn fileinto_folder(
        &self,
        name: &str,
        retry_file: Option<&str>,
    ) -> Result<(String, File)> {
        use mailrs_intake::maildir::{imap_subfolder, maildir_subfolder};
        let (home, lock) = self.lock_home()?;
        let boxes = backend::try_list_mailboxes_in(&self.maildir_root, &self.user)?;
        if let Some(filename) = retry_file {
            // A prior process may have filed this spool copy before the client
            // renamed its folder and reused the old name. The catalog retains
            // the physical Maildir across renames, including further renames.
            let id = mailrs_maildir::MessageId(filename.to_owned());
            for component in Catalog::load(&home)?.folders.into_keys() {
                let dir = mailrs_maildir::Maildir::open(home.join(&component));
                dir.check_delivery_directories()?;
                if dir.path_of(&id)?.is_some() {
                    return Ok((component, lock));
                }
            }
        }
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
            check_maildir(&home.join(&dir))?;
            return Ok((dir, lock));
        }

        let legacy = maildir_subfolder(name);
        if legacy == "." || legacy == ".." || legacy.starts_with("..mailrs-h-") {
            return Err(Error::Refused("[CANNOT] invalid delivery folder".into()));
        }
        let canonical = imap_subfolder(name);
        let catalog = Catalog::load(&home)?;
        if catalog
            .folders
            .values()
            .any(|folder| folder.name.eq_ignore_ascii_case(name))
        {
            return Err(Error::Store(format!("unavailable delivery folder: {name}")));
        }
        if catalog
            .folders
            .keys()
            .any(|dir| dir.eq_ignore_ascii_case(&legacy) || dir.eq_ignore_ascii_case(&canonical))
        {
            // The old physical name now belongs to a renamed mailbox.
            self.create_folder_locked(name, &home, &lock)?;
            let dir = self
                .mailbox(name)?
                .as_ref()
                .and_then(physical)
                .ok_or_else(|| Error::Store("missing newly created delivery folder".into()))?;
            return Ok((dir, lock));
        }

        // Older Sieve rules store Work/Client in .Work.Client until an
        // explicit hierarchical IMAP folder exists. Preserve its actual case.
        if let Some(dir) = boxes
            .iter()
            .filter(|m| m.path != home)
            .filter_map(physical)
            .find(|dir| dir.eq_ignore_ascii_case(&legacy))
        {
            check_maildir(&home.join(&dir))?;
            return Ok((dir, lock));
        }
        // An existing directory without new/ is absent from LIST. A standard
        // folder provisioned at login may also be missing entirely.
        if ["Sent", "Drafts", "Junk"]
            .iter()
            .any(|fixed| fixed.eq_ignore_ascii_case(name))
            && self
                .state
                .mailbox
                .store_ref()
                .get(backend::standard_folder_marker(&self.user).as_bytes())
                .map_err(std::io::Error::other)?
                .is_some()
        {
            return Err(Error::Store(format!("missing standard folder: {name}")));
        }
        for entry in std::fs::read_dir(&home)? {
            let entry = entry?;
            if entry.file_name().to_str().is_some_and(|n| {
                n.eq_ignore_ascii_case(&legacy) || n.eq_ignore_ascii_case(&canonical)
            }) {
                return Err(Error::Store(format!("unavailable delivery folder: {name}")));
            }
        }
        mailrs_maildir::Maildir::create(home.join(&legacy))?;
        Ok((legacy, lock))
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
