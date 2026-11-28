//! The maildir both cores deliver into, and the address form every lookup
//! expects.

use std::io::{self, Write};
use std::path::PathBuf;

/// Deliver one file to one recipient. `subfolder` is empty for INBOX
/// or a `.Maildir++Folder` for a sieve fileinto action. Returns `Ok(true)` on success, `Ok(false)` when the
/// target directory is absent.
///
/// A copy already there under the same name is left as it is: the spool
/// file is being drained again after an attempt that wrote it. On a
/// `retry` that also covers a copy a client has since moved to `cur/`
/// (`F:2,S`), which a second write to `new/` would duplicate; the `cur/`
/// listing is read only then.
pub fn deliver(
    maildir_root: &str,
    addr: &str,
    subfolder: &str,
    filename: &str,
    body: &[u8],
    retry: bool,
) -> std::io::Result<bool> {
    deliver_inner(maildir_root, addr, subfolder, filename, body, retry, true)
}

pub(crate) fn deliver_inner(
    maildir_root: &str,
    addr: &str,
    subfolder: &str,
    filename: &str,
    body: &[u8],
    retry: bool,
    provision: bool,
) -> io::Result<bool> {
    let Some(base) = mailbox_dir(maildir_root, addr) else {
        return Ok(false);
    };
    if !one_component(filename)
        || (!subfolder.is_empty() && (!subfolder.starts_with('.') || !one_component(subfolder)))
    {
        return Err(std::io::Error::new(
            std::io::ErrorKind::InvalidInput,
            "invalid mail delivery path component",
        ));
    }
    if !provision {
        let path = base.join(subfolder);
        mailrs_maildir::Maildir::open(path.clone()).check_delivery_directories()?;
        std::fs::read_dir(path.join("tmp"))?;
    }
    let user_new = if subfolder.is_empty() {
        base.join("new")
    } else {
        // Auto-create the Maildir++ subfolder skeleton on first fileinto,
        // matching what an IMAP client would do via CREATE — otherwise a
        // freshly-provisioned account can't receive filed mail.
        let sub = base.join(subfolder);
        if provision && (!retry || !sub.try_exists()?) {
            for leaf in ["cur", "new", "tmp"] {
                std::fs::create_dir_all(sub.join(leaf))?;
            }
        }
        sub.join("new")
    };
    if !user_new.is_dir() {
        return Ok(false);
    }
    let target = user_new.join(filename);
    let new_dir = std::fs::File::open(&user_new)?;
    match target.symlink_metadata() {
        Ok(meta) if meta.is_file() => {
            new_dir.sync_all()?;
            return Ok(true);
        }
        Ok(_) => return Err(io::Error::other("delivery target is not a regular file")),
        Err(e) if e.kind() == io::ErrorKind::NotFound => {}
        Err(e) => return Err(e),
    }
    if retry {
        let dir = mailrs_maildir::Maildir::open(base.join(subfolder));
        if dir
            .path_of(&mailrs_maildir::MessageId(filename.to_owned()))?
            .is_some()
        {
            return Ok(true);
        }
        // An earlier delivery may be in cur/. If that directory is offline,
        // leave the spool entry for another attempt.
        dir.check_delivery_directories()?;
    }
    // A spool retry recognizes the final name as a complete delivery. Never
    // expose that name while writing, and never replace a concurrent delivery.
    let tmp = base.join(subfolder).join("tmp");
    if provision {
        std::fs::create_dir_all(&tmp)?;
    }
    let mut staged = tempfile::NamedTempFile::new_in(tmp)?;
    staged.write_all(body)?;
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        staged
            .as_file()
            .set_permissions(std::fs::Permissions::from_mode(0o644))?;
    }
    staged.as_file().sync_all()?;
    match staged.persist_noclobber(&target) {
        Ok(_) => {}
        Err(e)
            if e.error.kind() == io::ErrorKind::AlreadyExists
                && target.symlink_metadata()?.is_file() => {}
        Err(e) => return Err(e.error),
    }
    new_dir.sync_all()?;
    Ok(true)
}

fn one_component(value: &str) -> bool {
    !value.contains('\0')
        && std::path::Path::new(value).file_name() == Some(std::ffi::OsStr::new(value))
}

/// Make sure `addr` has a maildir: an account gets its skeleton on first
/// delivery, because adding an account never made one and a fresh account's
/// first mail would otherwise sit in the spool for good.
pub fn ensure_maildir(maildir_root: &str, addr: &str) -> bool {
    let Some(base) = mailbox_dir(maildir_root, addr) else {
        return false;
    };
    if base.join("new").is_dir() {
        return true;
    }
    // Only provision below the configured volume. If it disappears, the
    // spool must wait for it instead of writing to the underlying filesystem.
    let domain = base
        .parent()
        .expect("mailbox_dir includes domain and local parts");
    for path in [
        domain.to_owned(),
        base.clone(),
        base.join("cur"),
        base.join("new"),
        base.join("tmp"),
    ] {
        if let Err(error) = std::fs::create_dir(&path)
            && (error.kind() != io::ErrorKind::AlreadyExists || !path.is_dir())
        {
            return false;
        }
    }
    tracing::info!(%addr, "provisioned maildir for account on first delivery");
    true
}

/// The form of a recipient address that every lookup here expects.
///
/// Maildir paths, account keys and alias keys are all written lowercase, so
/// a recipient has to be folded once before any of them is consulted.
/// RFC 5321 §2.4 makes the domain case-insensitive outright and urges hosts
/// to treat the mailbox the same way; every writer in this tree already does.
///
/// ASCII folding, not `to_lowercase`: addresses are ASCII or punycode
/// here, and Unicode folding has locale-shaped surprises (the Turkish
/// dotless i) that would map two distinct mailboxes onto one key.
pub fn canonical_recipient(addr: &str) -> String {
    addr.to_ascii_lowercase()
}

/// Whether `addr` has a maildir on disk: its `new/` dir exists. False for
/// malformed addresses.
pub fn has_maildir(maildir_root: &str, addr: &str) -> bool {
    mailbox_dir(maildir_root, addr).is_some_and(|base| base.join("new").is_dir())
}

/// Resolve a mailbox only when both address parts are single path components.
pub fn mailbox_dir(maildir_root: &str, addr: &str) -> Option<PathBuf> {
    let (local, domain) = addr.split_once('@')?;
    (one_component(local) && one_component(domain))
        .then(|| PathBuf::from(maildir_root).join(domain).join(local))
}

/// Turn a Maildir++ folder name from `fileinto` into a safe
/// disk-path segment. Dot-prefixed, and any embedded `/` is replaced
/// with `.` per the Maildir++ hierarchy convention.
pub fn maildir_subfolder(folder: &str) -> String {
    let cleaned = folder.trim().replace('/', ".").replace(['\\', '\0'], "");
    if cleaned.starts_with('.') {
        cleaned
    } else {
        format!(".{cleaned}")
    }
}

/// Name of the logical mailbox record inside a nested Kevy Maildir.
pub const HIERARCHY_MARKER: &str = "mailrs-folder-name";

/// Physical directory for an IMAP mailbox. A hierarchy has its own namespace
/// so a literal dot in an older folder name keeps its original meaning.
pub fn imap_subfolder(name: &str) -> String {
    use base64::{Engine as _, engine::general_purpose::URL_SAFE_NO_PAD};
    use sha2::{Digest, Sha256};
    let legacy = maildir_subfolder(name);
    if name.contains('/') || legacy == "." || legacy == ".." || legacy.starts_with("..mailrs-h-") {
        let digest = Sha256::digest(name.to_ascii_lowercase().as_bytes());
        format!("..mailrs-h-{}", URL_SAFE_NO_PAD.encode(digest))
    } else {
        legacy
    }
}

/// Read the logical name written before a nested Kevy mailbox was published.
/// Ordinary and pre-existing Maildirs without a marker retain their old names.
pub fn hierarchy_name(dir: &std::path::Path) -> std::io::Result<Option<String>> {
    let component = dir.file_name().and_then(|v| v.to_str()).unwrap_or("");
    if !component.starts_with("..mailrs-h-") {
        return Ok(None);
    }
    let name = match std::fs::read_to_string(dir.join(HIERARCHY_MARKER)) {
        Ok(name) => name,
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(None),
        Err(e) => return Err(e),
    };
    if !name.contains('/') || imap_subfolder(&name) != component {
        return Err(std::io::Error::new(
            std::io::ErrorKind::InvalidData,
            "invalid mailbox hierarchy marker",
        ));
    }
    Ok(Some(name))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn interrupted_delivery_leaves_the_spool_name_available_for_retry() {
        let scratch = tempfile::tempdir().unwrap();
        let root = scratch.path().to_str().unwrap();
        let addr = "user@example.test";
        let home = mailbox_dir(root, addr).unwrap();
        std::fs::create_dir_all(home.join("new")).unwrap();
        std::fs::create_dir_all(home.join("cur")).unwrap();
        std::fs::write(home.join("tmp"), b"unavailable").unwrap();
        assert!(deliver(root, addr, "", "message", b"first", false).is_err());
        assert!(!home.join("new/message").exists());
        std::fs::remove_file(home.join("tmp")).unwrap();
        assert!(deliver(root, addr, "", "message", b"retry", true).unwrap());
        assert!(deliver(root, addr, "", "message", b"later", true).unwrap());
        assert_eq!(std::fs::read(home.join("new/message")).unwrap(), b"retry");
    }

    #[test]
    fn retry_waits_for_the_processed_mail_directory_then_recognizes_the_original() {
        let scratch = tempfile::tempdir().unwrap();
        let root = scratch.path().to_str().unwrap();
        let addr = "user@example.test";
        assert!(ensure_maildir(root, addr));
        for folder in ["", ".Receipts"] {
            let home = mailbox_dir(root, addr).unwrap().join(folder);
            assert!(deliver(root, addr, folder, "receipt", b"invoice", false).unwrap());
            std::fs::rename(home.join("new/receipt"), home.join("cur/receipt:2,S")).unwrap();
            std::fs::rename(home.join("cur"), home.join("offline")).unwrap();
            assert!(deliver(root, addr, folder, "receipt", b"invoice", true).is_err());
            assert!(!home.join("new/receipt").exists());
            std::fs::rename(home.join("offline"), home.join("cur")).unwrap();
            assert!(deliver(root, addr, folder, "receipt", b"invoice", true).unwrap());
            assert!(!home.join("new/receipt").exists());
            assert_eq!(
                std::fs::read(home.join("cur/receipt:2,S")).unwrap(),
                b"invoice"
            );
        }
    }

    #[test]
    fn address_components_cannot_redirect_mailbox_provisioning() {
        let scratch = tempfile::tempdir().unwrap();
        let root = scratch.path().join("mail");
        let root = root.to_str().unwrap();
        for addr in [
            "../outside@example.test",
            "user@../outside",
            "..@example.test",
            "@example.test",
        ] {
            assert!(!ensure_maildir(root, addr));
            assert!(!has_maildir(root, addr));
            assert!(!deliver(root, addr, ".Work", "msg", b"mail", false).unwrap());
        }
        assert!(!std::path::Path::new(root).exists());
        assert!(!ensure_maildir(root, "user@example.test"));
        assert!(!std::path::Path::new(root).exists());
        std::fs::create_dir(root).unwrap();
        assert!(ensure_maildir(root, "user@example.test"));
        assert!(deliver(root, "user@example.test", ".Work", "msg", b"mail", false).unwrap());
    }
}
