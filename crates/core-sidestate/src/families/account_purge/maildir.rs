//! A deleted account's maildir, parked where delivery cannot find it and
//! an admin can move it back, until the purge removes it.
//!
//! ```text
//! <root>/<domain>/<local>                 the live maildir
//! <root>/.deleted/<domain>/<local>.<ts>   parked by the delete at <ts>
//! ```

use std::io;
use std::path::{Path, PathBuf};

/// The two directory names used for a mailbox on disk.
pub fn address_parts(address: &str) -> io::Result<(&str, &str)> {
    let parts = address.split_once('@').filter(|(local, domain)| {
        !local.is_empty()
            && !matches!(*local, "." | "..")
            && !domain.is_empty()
            && !domain.starts_with('.')
            && !domain.contains('@')
            && !address.contains(['/', '\\'])
            && !address.chars().any(char::is_control)
    });
    parts.ok_or_else(|| io::Error::new(io::ErrorKind::InvalidInput, "invalid mailbox address"))
}

/// Move `address`'s maildir to `<root>/.deleted/<domain>/<local>.<ts>`.
/// No maildir is nothing to do.
pub fn park(root: &Path, address: &str, ts: i64) -> io::Result<()> {
    let (local, domain) = address_parts(address)?;
    let from = root.join(domain).join(local);
    match std::fs::symlink_metadata(&from) {
        Ok(_) => {}
        Err(e) if e.kind() == io::ErrorKind::NotFound => return Ok(()),
        Err(e) => return Err(e),
    }
    let into = root.join(".deleted").join(domain);
    move_into(&from, &into, &format!("{local}.{ts}"), || {})?;
    tracing::info!(%address, to = %into.display(), "deleted account's maildir set aside");
    Ok(())
}

/// Move `from` to `into/name`, making `into` first. A purge removes
/// `into` when it is empty ([`let_go_of`]), and can do so between the two
/// steps; the move then finds no directory, so `into` is made again and the
/// move tried once more. `made` runs after `into` is first made.
fn move_into(from: &Path, into: &Path, name: &str, made: impl FnOnce()) -> io::Result<()> {
    std::fs::create_dir_all(into)?;
    made();
    match std::fs::rename(from, into.join(name)) {
        Err(e) if e.kind() == io::ErrorKind::NotFound && from.exists() => {
            std::fs::create_dir_all(into)?;
            std::fs::rename(from, into.join(name))
        }
        moved => moved,
    }
}

/// Every parked maildir of `address`, oldest first: one per delete, so an
/// address deleted, created again and deleted has two.
pub fn parked(root: &Path, address: &str) -> io::Result<Vec<PathBuf>> {
    let (local, domain) = address_parts(address)?;
    let dir = root.join(".deleted").join(domain);
    let entries = match std::fs::read_dir(&dir) {
        Ok(e) => e,
        Err(e) if e.kind() == io::ErrorKind::NotFound => return Ok(Vec::new()),
        Err(e) => return Err(e),
    };
    let mut out = Vec::new();
    for e in entries {
        let e = e?;
        let name = e.file_name();
        let Some(ts) = name
            .to_str()
            .and_then(|n| n.strip_prefix(local))
            .and_then(|rest| rest.strip_prefix('.'))
        else {
            continue;
        };
        // `<local>.<ts>` only: `a.b.<ts>` is not `a`'s
        if !ts.is_empty() && ts.bytes().all(|b| b.is_ascii_digit()) {
            out.push(e.path());
        }
    }
    out.sort();
    Ok(out)
}

/// Files and bytes under `dirs`.
pub fn measure(dirs: &[PathBuf]) -> io::Result<(u64, u64)> {
    let (mut files, mut bytes) = (0u64, 0u64);
    let mut stack: Vec<PathBuf> = dirs.to_vec();
    while let Some(d) = stack.pop() {
        for e in std::fs::read_dir(&d)? {
            let e = e?;
            let meta = e.metadata()?;
            if meta.is_dir() {
                stack.push(e.path());
            } else {
                files += 1;
                bytes += meta.len();
            }
        }
    }
    Ok((files, bytes))
}

/// Remove `dirs`, parked under `root`, and everything in them; then
/// `.deleted/<domain>/` and `.deleted/` where that left them empty.
pub fn remove(root: &Path, dirs: &[PathBuf]) -> io::Result<()> {
    for d in dirs {
        std::fs::remove_dir_all(d)?;
        let_go_of(root, d)?;
    }
    Ok(())
}

/// `parked` has left `<root>/.deleted/<domain>/` (removed, or moved back
/// by a restore): remove that directory and `.deleted/` if nothing else is
/// in them. `remove_dir` refuses a directory that is not empty, so a
/// maildir parked meanwhile is never touched.
pub fn let_go_of(root: &Path, parked: &Path) -> io::Result<()> {
    let deleted = root.join(".deleted");
    let Some(domain) = parked
        .parent()
        .filter(|p| p.parent() == Some(deleted.as_path()))
    else {
        return Ok(());
    };
    for dir in [domain, deleted.as_path()] {
        match std::fs::remove_dir(dir) {
            Ok(()) => {}
            Err(e) if e.kind() == io::ErrorKind::DirectoryNotEmpty => return Ok(()),
            Err(e) if e.kind() == io::ErrorKind::NotFound => {}
            Err(e) => return Err(e),
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn file(dir: &Path, name: &str, bytes: usize) {
        std::fs::create_dir_all(dir).unwrap();
        std::fs::write(dir.join(name), vec![b'x'; bytes]).unwrap();
    }

    #[test]
    fn addresses_used_on_disk_have_two_directory_names() {
        assert_eq!(
            address_parts("first.last+案内@example.test").unwrap(),
            ("first.last+案内", "example.test")
        );
        for address in [
            "",
            "reader@",
            ".@example.test",
            "team/news@example.test",
            "reader@.deleted",
        ] {
            assert_eq!(
                address_parts(address).unwrap_err().kind(),
                io::ErrorKind::InvalidInput
            );
        }
    }

    #[test]
    fn parking_moves_the_maildir_and_the_purge_finds_only_that_address() {
        let tmp = tempfile::tempdir().unwrap();
        let root = tmp.path();
        file(&root.join("x.test/a/cur"), "1:2,S", 10);
        file(&root.join("x.test/a/.Sent/new"), "2", 5);
        file(&root.join(".deleted/x.test/a.b.7"), "other", 1);
        file(&root.join(".deleted/x.test/ab.7"), "other", 1);
        park(root, "a@x.test", 100).unwrap();
        assert!(!root.join("x.test/a").exists());
        // a second account of the same name, deleted later
        file(&root.join("x.test/a/new"), "3", 2);
        park(root, "a@x.test", 200).unwrap();

        let dirs = parked(root, "a@x.test").unwrap();
        assert_eq!(
            dirs,
            [
                root.join(".deleted/x.test/a.100"),
                root.join(".deleted/x.test/a.200")
            ]
        );
        assert_eq!(measure(&dirs).unwrap(), (3, 17));
        remove(root, &dirs).unwrap();
        assert!(parked(root, "a@x.test").unwrap().is_empty());
        assert!(root.join(".deleted/x.test/a.b.7").exists());
        assert!(root.join(".deleted/x.test/ab.7").exists());
    }

    #[test]
    fn the_purge_removes_the_parents_it_emptied_and_no_other() {
        let tmp = tempfile::tempdir().unwrap();
        let root = tmp.path();
        file(&root.join("x.test/a/cur"), "1", 1);
        file(&root.join("y.test/b/cur"), "2", 1);
        file(&root.join("y.test/c/cur"), "3", 1);
        for address in ["a@x.test", "b@y.test", "c@y.test"] {
            park(root, address, 100).unwrap();
        }

        remove(root, &parked(root, "a@x.test").unwrap()).unwrap();
        assert!(!root.join(".deleted/x.test").exists());
        assert!(root.join(".deleted").exists(), "y.test is still parked");

        remove(root, &parked(root, "b@y.test").unwrap()).unwrap();
        assert!(root.join(".deleted/y.test/c.100").exists());

        remove(root, &parked(root, "c@y.test").unwrap()).unwrap();
        assert!(!root.join(".deleted").exists());
        assert!(
            root.join("x.test").exists(),
            "a live domain dir was removed"
        );
        // nothing parked is nothing to remove
        remove(root, &[]).unwrap();
    }

    #[test]
    fn parking_survives_a_purge_removing_the_empty_parent_meanwhile() {
        let tmp = tempfile::tempdir().unwrap();
        let root = tmp.path();
        file(&root.join("x.test/a/cur"), "1", 1);
        let into = root.join(".deleted/x.test");
        // a purge of the domain's last parked maildir lets go of the
        // directory just made, between making it and the move
        move_into(&root.join("x.test/a"), &into, "a.100", || {
            let_go_of(root, &into.join("b.50")).unwrap();
            assert!(!root.join(".deleted").exists());
        })
        .unwrap();
        assert!(into.join("a.100/cur/1").exists());
        assert_eq!(parked(root, "a@x.test").unwrap(), [into.join("a.100")]);
    }

    #[test]
    fn no_maildir_parks_nothing() {
        let tmp = tempfile::tempdir().unwrap();
        park(tmp.path(), "a@x.test", 1).unwrap();
        assert!(parked(tmp.path(), "a@x.test").unwrap().is_empty());
    }
}
