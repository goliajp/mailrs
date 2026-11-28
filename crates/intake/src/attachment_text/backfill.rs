//! Request and report shared by the attachment index maintenance routes.

/// Which mail a call is for.
#[derive(Debug, Clone, Copy, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Select {
    QrOnly,
    Text,
    Status,
}

#[derive(serde::Deserialize)]
pub struct BackfillQuery {
    /// Required: `qr_only`, `text`, or `status`.
    pub select: Option<Select>,
    /// Report without queueing. **Default true.**
    #[serde(default = "yes")]
    pub dry_run: bool,
    /// `select=text` only: stop the backlog run.
    #[serde(default)]
    pub stop: bool,
    /// `select=text` only: the memory limit the run stops at, in MiB.
    pub max_rss_mb: Option<u64>,
    /// The last thread the previous page finished: its `next_after`.
    pub after_user: Option<String>,
    pub after_thread: Option<String>,
    #[serde(default = "default_limit")]
    pub limit: u64,
    #[serde(default = "default_pause_ms")]
    pub pause_ms: u64,
}

fn yes() -> bool {
    true
}
fn default_limit() -> u64 {
    2000
}
fn default_pause_ms() -> u64 {
    50
}

/// What a walk found one stored copy to be.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Found {
    /// The copy or its file is gone.
    NoFile,
    /// No PDF, image or Office part.
    NothingReadable,
    /// Read at this generation.
    Done(mailrs_mailbox::AttachmentTextState),
    /// Waiting for the worker already.
    Queued,
    /// Text current, QR codes not read.
    QrOnly,
    /// Never read (`read_before` false), or read before OCR or Office.
    Text { read_before: bool },
}

impl Found {
    pub fn selected(&self, select: Select) -> bool {
        matches!(
            (self, select),
            (Found::QrOnly, Select::QrOnly) | (Found::Text { .. }, Select::Text)
        )
    }
}

/// Counts of one walk, by what each copy was.
#[derive(Debug, Default)]
pub struct Tally {
    pub walked: u64,
    pub no_file: u64,
    pub with_readable: u64,
    pub already_done: u64,
    pub done_failed: u64,
    pub done_too_large: u64,
    pub done_truncated: u64,
    pub already_queued: u64,
    pub qr_only: u64,
    pub never_read: u64,
    pub outdated_text: u64,
}

impl Tally {
    pub fn add(&mut self, found: &Found) {
        self.walked += 1;
        self.with_readable += u64::from(!matches!(found, Found::NoFile | Found::NothingReadable));
        match found {
            Found::NoFile => self.no_file += 1,
            Found::NothingReadable => {}
            Found::Done(d) => {
                self.already_done += 1;
                self.done_failed += u64::from(d.failed);
                self.done_too_large += u64::from(d.too_large);
                self.done_truncated += u64::from(d.truncated);
            }
            Found::Queued => self.already_queued += 1,
            Found::QrOnly => self.qr_only += 1,
            Found::Text { read_before: true } => self.outdated_text += 1,
            Found::Text { read_before: false } => self.never_read += 1,
        }
    }

    pub fn json(&self) -> serde_json::Value {
        serde_json::json!({
            "messages_walked": self.walked,
            // Read off disk. Far below `messages_walked` means the maildir
            // is not where this process looks, and every count after it is
            // low.
            "files_read": self.walked - self.no_file,
            "no_file": self.no_file,
            "with_readable": self.with_readable,
            "already_done": self.already_done,
            "already_done_failed": self.done_failed,
            "already_done_too_large": self.done_too_large,
            "already_done_truncated": self.done_truncated,
            "already_queued": self.already_queued,
            // behind, by kind; each selector takes its own
            "qr_only": self.qr_only,
            "never_read": self.never_read,
            "outdated_text": self.outdated_text,
        })
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, serde::Serialize, serde::Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum RunState {
    #[default]
    Running,
    Stopped,
    PausedMemory,
    PausedStorage,
    Done,
}

/// The saved progress of the run.
#[derive(Debug, Clone, Default, PartialEq, serde::Serialize, serde::Deserialize)]
pub struct Progress {
    pub state: RunState,
    /// The last thread whose copies are all read or skipped.
    pub after_user: Option<String>,
    pub after_thread: Option<String>,
    pub max_rss_bytes: u64,
    /// Fastcore's resident memory at the last reading; `None` when it
    /// could not be read.
    pub rss_bytes: Option<u64>,
    pub messages_walked: u64,
    pub queued: u64,
    pub never_read: u64,
    pub outdated_text: u64,
    pub already_done: u64,
    pub already_queued: u64,
    pub no_file: u64,
    pub batches: u64,
    pub started_at: i64,
    pub updated_at: i64,
}

/// This process's current resident memory, in bytes.
#[cfg(target_os = "macos")]
pub fn own_rss() -> Option<u64> {
    let mut info = std::mem::MaybeUninit::<libc::proc_taskinfo>::uninit();
    let len = size_of::<libc::proc_taskinfo>() as libc::c_int;
    // SAFETY: proc_pidinfo writes at most len bytes into the aligned task-info buffer.
    let written = unsafe {
        libc::proc_pidinfo(
            std::process::id() as libc::pid_t,
            libc::PROC_PIDTASKINFO,
            0,
            info.as_mut_ptr().cast(),
            len,
        )
    };
    if written != len {
        return None;
    }
    // SAFETY: a successful full-sized PROC_PIDTASKINFO query initialized the structure.
    Some(unsafe { info.assume_init() }.pti_resident_size)
}

/// This process's current resident memory, in bytes, when procfs exposes it.
#[cfg(not(target_os = "macos"))]
pub fn own_rss() -> Option<u64> {
    let status = std::fs::read_to_string("/proc/self/status").ok()?;
    let line = status.lines().find(|l| l.starts_with("VmRSS:"))?;
    let kb: u64 = line.split_whitespace().nth(1)?.parse().ok()?;
    Some(kb * 1024)
}
