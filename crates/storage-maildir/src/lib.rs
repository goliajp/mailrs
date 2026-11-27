#![deny(missing_docs)]
#![deny(rustdoc::broken_intra_doc_links)]

//! Maildir filesystem format helpers.
//!
//! `mailrs-maildir` implements the [Maildir] mail storage convention
//! invented by Daniel J. Bernstein for qmail and adopted by Dovecot,
//! Courier, mutt, neomutt, postfix, and many others. Messages are stored
//! as one file per message under `<root>/{tmp,new,cur}/`, with the
//! filename encoding a globally unique ID plus a flag suffix.
//!
//! This crate gives you the primitives — atomic delivery into `new/`,
//! directory scans, flag parsing/serialization, and `tmp/` cleanup —
//! without any mailbox-database, indexing, or IMAP/POP3 logic on top.
//!
//! This crate underpins the message storage in [mailrs], a Rust mail
//! server, and is published independently so other Rust projects can
//! reuse the Maildir layer.
//!
//! # Quick start
//!
//! ```no_run
//! use mailrs_maildir::Maildir;
//!
//! let md = Maildir::create("/var/mail/alice/INBOX").unwrap();
//! let id = md.deliver(b"From: a@example.com\r\nSubject: hi\r\n\r\nbody\r\n").unwrap();
//! for entry in md.scan_new().unwrap() {
//!     println!("{} flags={:?}", entry.id, entry.flags);
//! }
//! ```
//!
//! # What this crate does
//!
//! - **Atomic delivery**: [`Maildir::deliver`] writes to `tmp/`, fsyncs,
//!   then renames into `new/` — the standard Maildir reliability
//!   technique.
//! - **Directory scans**: [`Maildir::scan_new`] and [`Maildir::scan_cur`]
//!   list messages in each stage with their parsed flags.
//! - **Filename parsing**: [`parse_flags`] / [`serialize_flags`] /
//!   [`add_flag`] handle the `":2,FLAGS"` suffix convention.
//! - **Janitorial**: [`Maildir::cleanup_tmp`] removes stale partial
//!   deliveries.
//!
//! # What this crate does NOT do
//!
//! - No IMAP / POP3 protocol layer. See `mailrs-imap-proto`.
//! - No mailbox indexing or message search. The `cur/`-vs-`new/` split
//!   is the only state — there's no UID database here.
//! - No locking. Maildir is designed to be lock-free for delivery
//!   (atomic rename) and stage transitions (atomic rename).
//!
//! [Maildir]: https://cr.yp.to/proto/maildir.html
//! [mailrs]: https://github.com/goliajp/mailrs

use std::fmt;
use std::fs;
use std::io::{self, Write};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU32, Ordering};
use std::time::{Duration, SystemTime, UNIX_EPOCH};

mod flags;
// Flat re-export: the split is where the code lives, not what it is
// called. Every caller — in this workspace and on crates.io — keeps
// `mailrs_maildir::Flag` and `mailrs_maildir::parse_flags`.
pub use flags::*;

static SEQUENCE: AtomicU32 = AtomicU32::new(0);

/// A handle to a Maildir directory. Cheap to clone — only holds a path.
#[derive(Debug, Clone)]
pub struct Maildir {
    root: PathBuf,
}

/// Globally unique identifier of a delivered message, derived from the
/// filename in `new/` or `cur/` (the part before the `:2,FLAGS` suffix).
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct MessageId(pub String);

/// Resolve a stored blob reference against a mailbox root.
///
/// Returns the [`Maildir`] to open and the [`MessageId`] to fetch, or
/// `None` when the reference does not identify a message in this mailbox.
///
/// A dot-prefixed Maildir++ component selects a folder, as in
/// `.Sent/1234.M5`. Imported references can include a `cur/` or `new/`
/// prefix and a flags suffix. Lookups search both delivery directories,
/// including when the message has moved since the reference was recorded.
///
////// ```
/// use mailrs_maildir::{locate, MessageId};
/// let (dir, id) = locate("/data/maildir/x.com/bob", "1234.M5.host").unwrap();
/// assert_eq!(id, MessageId("1234.M5.host".into()));
/// assert!(dir.path().ends_with("bob"));
///
/// // Maildir++ subfolder.
/// let (dir, id) = locate("/data/maildir/x.com/bob", ".Sent/1234.M5").unwrap();
/// assert!(dir.path().ends_with(".Sent"));
/// assert_eq!(id, MessageId("1234.M5".into()));
///
/// // Not a subfolder: `fetch` looks in cur/ and new/ on its own.
/// let (_, id) = locate("/data/maildir/x.com/bob", "cur/1234.M5").unwrap();
/// assert_eq!(id, MessageId("cur/1234.M5".into()));
/// ```
pub fn locate(user_root: impl AsRef<Path>, blob_ref: &str) -> Option<(Maildir, MessageId)> {
    let (folder, id) = split_ref(blob_ref)?;
    let dir = if folder.is_empty() {
        Maildir::open(user_root)
    } else {
        Maildir::open(user_root.as_ref().join(folder))
    };
    Some((dir, MessageId(id.to_owned())))
}

/// Folder and flag-free filename of a stored body. Historical references may
/// also include the delivery subdirectory or flags from before a file moved.
pub fn body_key(blob_ref: &str) -> Option<(&str, &str)> {
    let (folder, id) = split_ref(blob_ref)?;
    Some((folder, message_base(id)?))
}

fn split_ref(blob_ref: &str) -> Option<(&str, &str)> {
    let raw = blob_ref.trim();
    let (folder, id) = match raw.split_once('/') {
        Some((sub, id)) if sub.starts_with('.') && filename_component(sub) => (sub, id),
        _ => ("", raw),
    };
    message_base(id)?;
    Some((folder, id))
}

fn filename_component(value: &str) -> bool {
    !value.contains('\0') && Path::new(value).file_name() == Some(std::ffi::OsStr::new(value))
}

// Imported indexes can include the delivery directory and the flags a file
// had at import time. Neither is part of its persistent message identifier.
fn message_base(id: &str) -> Option<&str> {
    let file = id
        .strip_prefix("cur/")
        .or_else(|| id.strip_prefix("new/"))
        .unwrap_or(id);
    let base = file.split(':').next()?;
    (filename_component(file) && filename_component(base)).then_some(base)
}

/// The file `blob_ref` names under `user_root`, found the way [`locate`]
/// finds it: in `new/` or `cur/`, whatever `:2,` flags its name has
/// gained. `Ok(None)` when there is no such file.
pub fn find(user_root: impl AsRef<Path>, blob_ref: &str) -> io::Result<Option<PathBuf>> {
    match locate(user_root, blob_ref) {
        Some((dir, id)) => dir.path_of(&id),
        None => Ok(None),
    }
}

/// One scanned message entry from `new/` or `cur/`.
#[derive(Debug)]
pub struct Entry {
    /// Identifier (filename without the `:2,FLAGS` suffix).
    pub id: MessageId,
    /// Absolute path on disk.
    pub path: PathBuf,
    /// Flags parsed from the filename suffix.
    pub flags: Vec<Flag>,
}

/// Process-wide cache of "paths whose tmp/new/cur we've already
/// ensured exist". Populated lazily by [`Maildir::create_cached`].
///
/// **Why a static is OK here:** the set of Maildir paths a single
/// process touches is bounded by the user count, which is bounded
/// by the underlying storage anyway. Memory is one `PathBuf` per
/// distinct user, ~few hundred KiB at the high end.
static ENSURED_PATHS: std::sync::LazyLock<dashmap::DashMap<PathBuf, ()>> =
    std::sync::LazyLock::new(dashmap::DashMap::new);

impl Maildir {
    /// Create a Maildir at the given path, creating `tmp/`, `new/`, and
    /// `cur/` if they don't already exist.
    pub fn create(path: impl AsRef<Path>) -> io::Result<Self> {
        let root = path.as_ref().to_path_buf();
        fs::create_dir_all(root.join("tmp"))?;
        fs::create_dir_all(root.join("new"))?;
        fs::create_dir_all(root.join("cur"))?;
        Ok(Self { root })
    }

    /// Like [`Maildir::create`] but caches the per-path
    /// "tmp/new/cur ensured" outcome in a process-wide
    /// `DashMap<PathBuf, ()>`. The first call per `path` does the
    /// usual three `create_dir_all` syscalls; every subsequent
    /// call for the same path is a single DashMap lookup
    /// (~10 ns) and skips the syscalls entirely.
    ///
    /// **When to use:** inbound delivery hot paths where the same
    /// user receives many messages — the per-message
    /// `create_dir_all` is the same 12-syscall storm wasted every
    /// time. Profile data on mailrs's inbound SMTP path showed
    /// `stat` + `DirBuilder::_create` taking ~37% of CPU before
    /// this cache existed (samply, 2026-05-24).
    ///
    /// **When NOT to use:** one-off setup paths (admin tool
    /// creating a new user's mailbox, test setup, etc.) —
    /// [`Maildir::create`] is fine there and never hits a cache
    /// miss penalty.
    ///
    /// Cache entries never expire. If you intentionally delete a
    /// user's Maildir directory while the process is running,
    /// call [`Maildir::invalidate_cache`] to drop the stale
    /// "ensured" marker.
    pub fn create_cached(path: impl AsRef<Path>) -> io::Result<Self> {
        let root = path.as_ref().to_path_buf();
        if ENSURED_PATHS.contains_key(&root) {
            // Fast path — directories already known to exist.
            return Ok(Self { root });
        }
        // Slow path — first sight of this path; do the syscalls.
        fs::create_dir_all(root.join("tmp"))?;
        fs::create_dir_all(root.join("new"))?;
        fs::create_dir_all(root.join("cur"))?;
        ENSURED_PATHS.insert(root.clone(), ());
        Ok(Self { root })
    }

    /// Drop the cached "tmp/new/cur ensured" marker for `path`.
    /// Call after manually removing or recreating a Maildir on
    /// disk so the next [`Maildir::create_cached`] call re-runs
    /// the `create_dir_all` syscalls.
    pub fn invalidate_cache(path: impl AsRef<Path>) {
        ENSURED_PATHS.remove(path.as_ref());
    }

    /// The directory this handle points at.
    pub fn path(&self) -> &Path {
        &self.root
    }

    /// Open an existing Maildir. Does not check that the subdirectories
    /// exist — use [`Maildir::create`] for guaranteed setup.
    pub fn open(path: impl AsRef<Path>) -> Self {
        Self {
            root: path.as_ref().to_path_buf(),
        }
    }

    /// Atomically deliver a message: write the body to `tmp/`, fdatasync,
    /// then rename to `new/`. Returns the generated [`MessageId`].
    ///
    /// File durability uses `sync_data` (fdatasync on Linux, fsync on
    /// macOS where the kernel makes no distinction): the newly-written
    /// file's data + size inode metadata are persisted but the access
    /// timestamps are not flushed. On Linux this saves one journal
    /// write per delivery compared to `sync_all` (~100-300 µs on NVMe,
    /// proportionally more on rotating storage); on macOS the call
    /// degenerates to `fsync` and is identical to `sync_all`.
    pub fn deliver(&self, data: &[u8]) -> io::Result<MessageId> {
        self.deliver_at(data, None)
    }

    /// Keep an imported arrival timestamp in the name while retaining the
    /// complete unique filename generated for this delivery.
    pub fn deliver_at(&self, data: &[u8], internal_date: Option<i64>) -> io::Result<MessageId> {
        let unique = self.generate_filename();
        let filename = match internal_date {
            Some(epoch) => format!("{epoch}.I{unique}"),
            None => unique,
        };
        let new = self.root.join("new");
        let directory = fs::File::open(&new)?;
        self.stage(data)?.persist_noclobber(new.join(&filename))?;
        directory.sync_all()?;
        Ok(MessageId(filename))
    }

    /// Stage and sync all message bodies before publishing the first one.
    /// Each name appears atomically in `new/`. The final directory sync is
    /// shared across the batch. Returned IDs follow the input order.
    ///
    /// If publication fails partway through, an already published message
    /// can remain visible. A failure to sync the directory leaves durability
    /// uncertain. An empty batch performs no filesystem operations.
    pub fn deliver_batch(&self, messages: &[&[u8]]) -> io::Result<Vec<MessageId>> {
        if messages.is_empty() {
            return Ok(Vec::new());
        }
        let new = self.root.join("new");
        let directory = fs::File::open(&new)?;
        let mut staged = Vec::with_capacity(messages.len());
        for msg in messages {
            staged.push((MessageId(self.generate_filename()), self.stage(msg)?));
        }
        let mut ids = Vec::with_capacity(staged.len());
        for (id, path) in staged {
            path.persist_noclobber(new.join(&id.0))?;
            ids.push(id);
        }
        directory.sync_all()?;
        Ok(ids)
    }

    fn stage(&self, data: &[u8]) -> io::Result<tempfile::TempPath> {
        let mut builder = tempfile::Builder::new();
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            // Retain File::create's mode subject to the process umask.
            builder.permissions(fs::Permissions::from_mode(0o666));
        }
        let mut file = builder.tempfile_in(self.root.join("tmp"))?;
        file.write_all(data)?;
        file.as_file().sync_data()?;
        Ok(file.into_temp_path())
    }

    /// generate a unique maildir filename: {timestamp}.M{micros}P{pid}Q{seq}.{hostname}
    fn generate_filename(&self) -> String {
        let now = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .unwrap_or_default();
        let secs = now.as_secs();
        let micros = now.subsec_micros();
        let pid = std::process::id();
        let seq = SEQUENCE.fetch_add(1, Ordering::Relaxed);
        let hostname = hostname::get()
            .map(|h| h.to_string_lossy().into_owned())
            .unwrap_or_else(|_| "localhost".to_string());
        format!("{secs}.M{micros}P{pid}Q{seq}.{hostname}")
    }

    /// Scan `new/` for unprocessed messages — the messages a delivery
    /// agent has just dropped off but no client has acknowledged yet.
    pub fn scan_new(&self) -> io::Result<Vec<Entry>> {
        self.scan_dir("new")
    }

    /// Scan `cur/` for processed messages — once a client has read a
    /// message it should be moved from `new/` to `cur/` (and the
    /// filename suffix updated with the new flags).
    pub fn scan_cur(&self) -> io::Result<Vec<Entry>> {
        self.scan_dir("cur")
    }

    fn scan_dir(&self, subdir: &str) -> io::Result<Vec<Entry>> {
        let dir = self.root.join(subdir);
        let mut entries = Vec::new();

        for entry in fs::read_dir(dir)? {
            let entry = entry?;
            let path = entry.path();
            if !path.is_file() {
                continue;
            }
            let filename = path.file_name().and_then(|n| n.to_str()).unwrap_or("");

            let (id_part, flags) = if let Some(colon_pos) = filename.find(':') {
                let id = &filename[..colon_pos];
                let info = &filename[colon_pos..];
                (id.to_string(), parse_flags(info))
            } else {
                (filename.to_string(), vec![])
            };

            entries.push(Entry {
                id: MessageId(id_part),
                path,
                flags,
            });
        }

        Ok(entries)
    }

    /// Remove files in `tmp/` older than `max_age`. These are leftover
    /// partial deliveries from crashed processes. Returns the number of
    /// files removed.
    pub fn cleanup_tmp(&self, max_age: Duration) -> io::Result<u32> {
        let tmp_dir = self.root.join("tmp");
        let mut cleaned = 0u32;
        let now = SystemTime::now();

        for entry in fs::read_dir(tmp_dir)? {
            let entry = entry?;
            let metadata = entry.metadata()?;
            if !metadata.is_file() {
                continue;
            }
            if let Ok(modified) = metadata.modified()
                && let Ok(age) = now.duration_since(modified)
                && age > max_age
            {
                fs::remove_file(entry.path())?;
                cleaned += 1;
            }
        }

        Ok(cleaned)
    }
}

impl fmt::Display for MessageId {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{}", self.0)
    }
}

/// Read-by-id, mark-processed, and delete primitives (the receiver/core
/// consumption path), kept out of lib.rs to hold it under the size limit.
mod access;

#[cfg(test)]
mod tests;
