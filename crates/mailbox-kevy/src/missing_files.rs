//! The weekly check's record of unreadable message files, and when it last
//! finished. What the records say is fastcore's; this only keeps them.

use std::io;

use crate::KevyMailboxStore;
use crate::keys;

impl KevyMailboxStore {
    /// Every recorded message, as `({user}\t{message_id}, record)`.
    pub fn missing_files(&self) -> io::Result<Vec<(String, String)>> {
        Ok(self
            .store()
            .hgetall(keys::MISSING_FILES)?
            .into_iter()
            .map(|(f, v)| {
                (
                    String::from_utf8_lossy(&f).into_owned(),
                    String::from_utf8_lossy(&v).into_owned(),
                )
            })
            .collect())
    }

    /// Record a message unless it is already recorded; true when this call
    /// recorded it.
    pub fn record_missing_file(
        &self,
        user: &str,
        message_id: &str,
        record: &str,
    ) -> io::Result<bool> {
        Ok(self.store().hsetnx(
            keys::MISSING_FILES,
            keys::missing_file(user, message_id).as_bytes(),
            record.as_bytes(),
        )?)
    }

    /// Drop a message's record, once its file reads again or the message
    /// is gone.
    pub fn forget_missing_file(&self, field: &str) -> io::Result<()> {
        self.store()
            .hdel(keys::MISSING_FILES, &[field.as_bytes()])?;
        Ok(())
    }

    /// The last finished check; `None` before the first.
    pub fn missing_files_check(&self) -> io::Result<Option<String>> {
        Ok(self
            .store()
            .hget(keys::MISSING_FILES_CHECK, keys::MISSING_FILES_CHECK_FIELD)?
            .map(|raw| String::from_utf8_lossy(&raw).into_owned()))
    }

    /// Replace the last finished check.
    pub fn set_missing_files_check(&self, check: &str) -> io::Result<()> {
        self.store().hset(
            keys::MISSING_FILES_CHECK,
            &[(keys::MISSING_FILES_CHECK_FIELD, check.as_bytes())],
        )?;
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use std::sync::Arc;

    use kevy_embedded::{Config, Store};

    use crate::KevyMailboxStore;

    #[test]
    fn a_message_is_recorded_once_and_forgotten_by_its_field() {
        let store = KevyMailboxStore::new(Arc::new(Store::open(Config::default()).unwrap()));
        assert!(store.missing_files().unwrap().is_empty());
        assert!(store.record_missing_file("u@x", "m1", "first").unwrap());
        assert!(!store.record_missing_file("u@x", "m1", "second").unwrap());
        assert_eq!(
            store.missing_files().unwrap(),
            vec![("u@x\tm1".to_string(), "first".to_string())]
        );
        store.forget_missing_file("u@x\tm1").unwrap();
        assert!(store.missing_files().unwrap().is_empty());
        assert_eq!(store.missing_files_check().unwrap(), None);
        store.set_missing_files_check("{}").unwrap();
        assert_eq!(store.missing_files_check().unwrap().as_deref(), Some("{}"));
    }
}
