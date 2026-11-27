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
    let user_new = if subfolder.is_empty() {
        base.join("new")
    } else {
        // Auto-create the Maildir++ subfolder skeleton on first fileinto,
        // matching what an IMAP client would do via CREATE — otherwise a
        // freshly-provisioned account can't receive filed mail.
        let sub = base.join(subfolder);
        for leaf in ["cur", "new", "tmp"] {
            std::fs::create_dir_all(sub.join(leaf))?;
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
    if retry && in_cur(&user_new, filename) {
        tracing::info!(%addr, file = %filename, "maildir copy already written by an earlier attempt");
        return Ok(true);
    }
    // A spool retry recognizes the final name as a complete delivery. Never
    // expose that name while writing, and never replace a concurrent delivery.
    let tmp = base.join(subfolder).join("tmp");
    std::fs::create_dir_all(&tmp)?;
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

/// Whether the `cur/` beside `new` holds `filename`, with or without its
/// `:2,<flags>` suffix.
fn in_cur(new: &std::path::Path, filename: &str) -> bool {
    let Some(cur) = new.parent().map(|p| p.join("cur")) else {
        return false;
    };
    let Ok(entries) = std::fs::read_dir(cur) else {
        return false;
    };
    entries.flatten().any(|e| {
        let name = e.file_name();
        let name = name.to_string_lossy();
        name.split(':').next() == Some(filename)
    })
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
    for leaf in ["cur", "new", "tmp"] {
        if std::fs::create_dir_all(base.join(leaf)).is_err() {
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
        std::fs::write(home.join("tmp"), b"unavailable").unwrap();
        assert!(deliver(root, addr, "", "message", b"first", false).is_err());
        assert!(!home.join("new/message").exists());
        std::fs::remove_file(home.join("tmp")).unwrap();
        assert!(deliver(root, addr, "", "message", b"retry", true).unwrap());
        assert!(deliver(root, addr, "", "message", b"later", true).unwrap());
        assert_eq!(std::fs::read(home.join("new/message")).unwrap(), b"retry");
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
        assert!(ensure_maildir(root, "user@example.test"));
        assert!(deliver(root, "user@example.test", ".Work", "msg", b"mail", false).unwrap());
    }
}
