//! A pending catalog entry reserves the physical name until index cleanup
//! finishes. The staged Maildir keeps the identity of each unprocessed body.
use std::fs::{self, File};
use std::path::Path;

use mailrs_mail_protocols::backend::{Error, Result};

use super::{account::FcMailbox, forget::Doomed, real::RealAccount};
use crate::imap::backend::{
    self,
    catalog::{Catalog, Deletion},
};

impl RealAccount {
    pub(super) fn delete_personal_folder(&self, folder: &FcMailbox) -> Result<bool> {
        let (home, lock) = self.lock_home()?;
        let Some(current) = self.mailbox(&folder.name)? else {
            return Ok(false);
        };
        if current.path == home
            || current.path != folder.path
            || Some(self.uidvalidity(&current)?) != folder.selected_generation
        {
            return Ok(false);
        }
        let component = current
            .path
            .file_name()
            .and_then(|s| s.to_str())
            .ok_or_else(|| Error::Store("invalid folder directory".into()))?;
        mailrs_maildir::Maildir::open(&current.path).check_delivery_directories()?;
        if fs::read_dir(current.path.join("tmp"))?
            .next()
            .transpose()?
            .is_some()
        {
            return Err(Error::Refused(
                "[INUSE] mailbox has a pending delivery".into(),
            ));
        }
        for entry in fs::read_dir(&current.path)? {
            let entry = entry?;
            let ty = entry.file_type()?;
            let name = entry.file_name();
            match name.to_str() {
                Some("cur" | "new" | "tmp") if ty.is_dir() => {}
                Some(
                    mailrs_intake::maildir::HIERARCHY_MARKER | backend::catalog::MAPPED_MARKER,
                ) if ty.is_file() => {}
                _ => {
                    return Err(Error::Refused(
                        "[CANNOT] mailbox contains unmanaged files".into(),
                    ));
                }
            }
        }
        for leaf in ["new", "cur"] {
            for entry in fs::read_dir(current.path.join(leaf))? {
                let entry = entry?;
                if !entry.file_type()?.is_file() || entry.file_name().to_str().is_none() {
                    return Err(Error::Refused(
                        "[CANNOT] mailbox contains unmanaged files".into(),
                    ));
                }
            }
        }
        let mut catalog = Catalog::load(&home)?;
        let staging = tempfile::Builder::new()
            .prefix("imap-delete-")
            .tempdir_in(&home)?;
        let staging_name = staging
            .path()
            .file_name()
            .unwrap()
            .to_string_lossy()
            .into_owned();
        // Invalidate open handles before detaching the directory, including when
        // a later CREATE or Sieve delivery reuses its former physical name.
        let generation =
            backend::generation(&self.state, &self.user, &current.state_name, true, 1)?;
        catalog.generation = catalog.generation.max(generation);
        catalog.folders.remove(component);
        catalog.deleting = Some(Deletion {
            component: component.into(),
            staging: staging_name,
            cleaned: false,
        });
        // Keep staging even if publication returns a directory fsync error.
        let _ = staging.keep();
        lock.sync_all()?;
        catalog.save(&home)?;
        self.finish_folder_deletion(&home)?;
        Ok(true)
    }

    /// Called with the account's exclusive namespace lock, including on login.
    pub(super) fn finish_folder_deletion(&self, home: &Path) -> Result<()> {
        let mut catalog = Catalog::load(home)?;
        let Some(pending) = catalog.deleting.take() else {
            return Ok(());
        };
        let source = home.join(&pending.component);
        let staging = home.join(&pending.staging);
        let body = staging.join("maildir");
        if !pending.cleaned {
            if !body.try_exists()? {
                fs::rename(&source, &body)?;
            }
            File::open(&staging)?.sync_all()?;
            File::open(home)?.sync_all()?;
            #[cfg(all(test, feature = "abort-hook"))]
            if std::env::var_os("MAILRS_TEST_ABORT_DETACHED_FOLDER").is_some() {
                std::process::abort();
            }
            let staged = mailrs_maildir::Maildir::open(&body);
            // Only the physical component enters a subfolder blob reference.
            let original = FcMailbox {
                name: pending.component.clone(),
                state_name: pending.component.clone(),
                path: source,
                selected_generation: None,
            };
            let mut net = self.state.net_conn();
            for entry in staged.scan_new()?.into_iter().chain(staged.scan_cur()?) {
                let known = Doomed::read(&original, &entry.path)?;
                self.forget_file(&known, Some(&original.path))?;
                mailrs_intake::mail_files::remove_file(net.as_mut(), &self.user, &entry.path)?;
            }
            for leaf in ["new", "cur"] {
                File::open(body.join(leaf))?.sync_all()?;
            }
            catalog.deleting = Some(Deletion {
                cleaned: true,
                ..pending
            });
            catalog.save(home)?;
            catalog.deleting = None;
        }
        // Remove only Mailrs metadata and empty directories. An unexpected
        // operator file must survive even if cleanup is interrupted and retried.
        for marker in [
            mailrs_intake::maildir::HIERARCHY_MARKER,
            backend::catalog::MAPPED_MARKER,
        ] {
            allow_missing(fs::remove_file(body.join(marker)))?;
        }
        for leaf in ["cur", "new", "tmp"] {
            allow_missing(fs::remove_dir(body.join(leaf)))?;
        }
        allow_missing(fs::remove_dir(body))?;
        allow_missing(fs::remove_dir(staging))?;
        catalog.save(home)?;
        Ok(())
    }
}

fn allow_missing(result: std::io::Result<()>) -> std::io::Result<()> {
    match result {
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(()),
        result => result,
    }
}
