//! Embedded cores own their database in-process. Only active decisions need a lock.
use std::collections::HashSet;
use std::sync::{LazyLock, Mutex};

type ActiveKey = (usize, String);
static ACTIVE: LazyLock<Mutex<HashSet<ActiveKey>>> = LazyLock::new(Mutex::default);

pub struct EmbeddedBatchGuard(ActiveKey);

impl EmbeddedBatchGuard {
    pub fn try_lock<T>(database: &T, observation: &str) -> Option<Self> {
        let key = (std::ptr::from_ref(database).addr(), observation.to_owned());
        let mut active = ACTIVE.lock().unwrap_or_else(|e| e.into_inner());
        if active.insert(key.clone()) {
            Some(Self(key))
        } else {
            None
        }
    }
}

impl Drop for EmbeddedBatchGuard {
    fn drop(&mut self) {
        ACTIVE
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .remove(&self.0);
    }
}
