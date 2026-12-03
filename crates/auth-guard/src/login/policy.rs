/// One counted scope's threshold and lock.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Limits {
    /// Failures within the window that arm the lock.
    pub max_failures: u32,
    /// Window length, seconds.
    pub window_secs: u64,
    /// First lock, seconds; each consecutive lock within a day doubles it.
    pub base_lock_secs: u64,
    /// Longest lock, seconds.
    pub max_lock_secs: u64,
}

/// Thresholds for all four scopes and the familiar-source memory.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct LoginPolicy {
    /// One source guessing at one account.
    pub source_account: Limits,
    /// One source, any account.
    pub source: Limits,
    /// Consecutive failures against one account from any source.
    pub account: Limits,
    /// Failures across everything that close the door to unfamiliar
    /// sources until the window has room again.
    pub global_max_failures: u32,
    /// Window of the global count, seconds.
    pub global_window_secs: u64,
    /// How long a successful sign-in keeps its source familiar, seconds.
    pub familiar_secs: u64,
    /// Familiar sources kept per account; the oldest go first.
    pub familiar_max: usize,
}

impl Default for LoginPolicy {
    fn default() -> Self {
        Self {
            source_account: Limits {
                max_failures: 5,
                window_secs: 15 * 60,
                base_lock_secs: 30 * 60,
                max_lock_secs: 24 * 3600,
            },
            source: Limits {
                max_failures: 5,
                window_secs: 3600,
                base_lock_secs: 3600,
                max_lock_secs: 24 * 3600,
            },
            account: Limits {
                max_failures: 5,
                window_secs: 86400,
                base_lock_secs: 86400,
                max_lock_secs: 86400,
            },
            global_max_failures: 100,
            global_window_secs: 10 * 60,
            familiar_secs: 30 * 24 * 3600,
            familiar_max: 20,
        }
    }
}

/// What a mail-protocol sign-in's password turned out to be.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ProtocolCheck {
    /// One of the account's app passwords, by id.
    AppPassword(String, Option<[String; 2]>),
    /// Not an app password; the account password may be tried.
    TryAccountPassword,
    /// Not an app password, and this account takes app passwords only.
    AppOnly,
    /// The configured store could not establish which credentials are allowed.
    Unavailable,
}
