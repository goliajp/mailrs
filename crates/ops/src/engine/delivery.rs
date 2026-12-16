//! Whether a firing notice reached anyone. It counts as notified once a
//! channel delivered it; while every channel that tried refused it, it is
//! tried again on a backoff, until one delivers it or the alert clears.

use super::machine::{NoticeKind, Phase, retry_after};
use super::{Engine, Notice, notice};

impl Engine {
    /// What became of the firing notice of `rule` on `object`, sent at
    /// `at`. Ignored when nothing is awaited for it (it cleared, or an
    /// earlier outcome settled it).
    pub fn delivered(&mut self, rule: &str, object: &str, ok: bool, at: i64) {
        let key = (rule.to_string(), object.to_string());
        let Some(st) = self.states.get_mut(&key) else {
            return;
        };
        let Some(u) = st.undelivered.as_mut() else {
            return;
        };
        match ok {
            true => {
                st.undelivered = None;
                st.notified_at = Some(at);
            }
            false => {
                u.refused += 1;
                u.retry_at = Some(at + retry_after(u.refused));
            }
        }
        let st = st.clone();
        self.persist(rule, object, &st);
    }

    /// The firing notices whose retry is due: still firing, refused by
    /// every channel last time, and waited out.
    pub fn retries(&mut self, now: i64) -> Vec<Notice> {
        let due: Vec<(String, String)> = self
            .states
            .iter()
            .filter(|(_, st)| {
                st.phase == Phase::Firing
                    && st
                        .undelivered
                        .as_ref()
                        .and_then(|u| u.retry_at)
                        .is_some_and(|at| at <= now)
            })
            .map(|(key, _)| key.clone())
            .collect();
        let mut out = Vec::new();
        for (name, object) in due {
            let Some(rule) = self.rules.iter().copied().find(|r| r.name == name) else {
                continue;
            };
            let Some(st) = self.states.get_mut(&(name, object.clone())) else {
                continue;
            };
            if let Some(u) = st.undelivered.as_mut() {
                u.retry_at = None;
            }
            let st = st.clone();
            self.persist(rule.name, &object, &st);
            let mut n = notice(rule, &object, NoticeKind::Firing, &st, now);
            n.under = rule.depends.and_then(|d| self.covering(d));
            out.push(n);
        }
        out
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_wait_grows_to_an_hour() {
        let waits: Vec<i64> = (1..=6).map(retry_after).collect();
        assert_eq!(waits, [60, 300, 900, 3600, 3600, 3600]);
    }
}
