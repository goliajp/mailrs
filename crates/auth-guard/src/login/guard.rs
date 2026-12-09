//! What a login entry point asks, and what it is told.

use std::io;
use std::net::IpAddr;

use async_trait::async_trait;

use super::ProtocolCheck;
use crate::alerts::Alert;

/// What [`LoginGuard::check`] decided.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Verdict {
    /// Go on and verify the credentials.
    Allowed,
    /// The shared guard could not check policy. Refuse temporarily.
    Unavailable,
    /// Refuse without verifying. Which scope tripped is deliberately not
    /// said: the caller shows "too many attempts, try again in N minutes".
    Locked {
        /// Seconds until the attempt is worth making again.
        retry_after_secs: u64,
    },
}

impl Verdict {
    /// Whole minutes to show a person, at least one.
    pub fn retry_after_minutes(&self) -> u64 {
        match self {
            Verdict::Allowed | Verdict::Unavailable => 0,
            Verdict::Locked { retry_after_secs } => retry_after_secs.div_ceil(60).max(1),
        }
    }
}

/// The guard every login entry point asks.
#[async_trait]
pub trait LoginGuard: Send + Sync {
    /// For a mail-protocol sign-in: whether `secret` is one of
    /// `account`'s app passwords, and if not, whether its own password may
    /// be tried. A guard with no shared store knows no app passwords.
    async fn protocol_password(&self, account: &str, secret: &str) -> ProtocolCheck {
        let _ = (account, secret);
        ProtocolCheck::TryAccountPassword
    }

    /// Whether an already authenticated device is still registered for this owner.
    /// A storage error cannot establish continued access.
    async fn device_registered(
        &self,
        _account: &str,
        _id: &str,
        _owner: Option<[String; 2]>,
    ) -> bool {
        false
    }

    /// Before verifying credentials. Records nothing.
    async fn check(&self, source: IpAddr, account: &str) -> Verdict;

    /// Interactive sign-in may satisfy an account lock with an administrator code.
    /// A source or global lock still takes precedence.
    async fn password_gate(&self, source: IpAddr, account: &str) -> (Verdict, u64) {
        (self.check(source, account).await, 0)
    }

    /// Clear an armed challenge only after all required factors passed.
    async fn approved(&self, _account: &str) -> io::Result<()> {
        Ok(())
    }

    /// The credentials were wrong, or name no account.
    async fn failed(&self, source: IpAddr, account: &str);

    /// The credentials were right. Clears this source's count against
    /// this account and makes the source familiar to it.
    async fn succeeded(&self, source: IpAddr, account: &str);

    /// An independent application credential establishes familiarity but
    /// does not interrupt a run of guesses against the account password.
    async fn app_succeeded(&self, source: IpAddr, account: &str) {
        self.succeeded(source, account).await
    }

    /// Keep the fact of an attempt, and log it.
    async fn record(&self, event: crate::events::LoginEvent);

    /// The facts kept, newest first.
    async fn events(
        &self,
        query: crate::events::Query,
    ) -> io::Result<Vec<crate::events::LoginEvent>>;

    /// Successful mail-protocol sign-ins of the last `days` days, by
    /// account, protocol and kind of password.
    async fn protocol_usage(&self, days: u64) -> io::Result<Vec<crate::protocol_usage::Usage>>;

    /// Up to `max` queued alerts, oldest first, taken off the queue.
    async fn take_alerts(&self, max: usize) -> io::Result<Vec<Alert>>;

    /// Queue an alert the caller saw happen, for the same digest the
    /// guard's own alerts go to. Whether it was queued: one about the same
    /// kind and subject shortly before is not repeated.
    async fn raise(&self, alert: Alert) -> io::Result<bool>;
}
