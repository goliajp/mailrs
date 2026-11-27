//! PostgreSQL operations specific to a historical fraud rescan.
use super::CoreRpcState;
use mailrs_core_routes::fraud_rescan::RescanHost;
use std::io;
use tokio::runtime::Handle;

impl RescanHost for CoreRpcState {
    fn newest_raw(&self, user: &str, tid: &str) -> io::Result<Option<(String, Vec<u8>)>> {
        let rt = Handle::current();
        let row: Option<(String, String)> = rt
            .block_on(
                sqlx::query_as(
                    "SELECT message_id, maildir_id FROM (
               SELECT DISTINCT ON (m.message_id) m.message_id, m.maildir_id, m.date_epoch
               FROM messages m JOIN mailboxes b ON b.id=m.mailbox_id
               WHERE b.user_address=$1 AND m.thread_id=$2 AND m.maildir_id <> ''
               ORDER BY m.message_id,m.id
             ) copies ORDER BY date_epoch DESC,message_id DESC LIMIT 1",
                )
                .bind(user)
                .bind(tid)
                .fetch_optional(&self.pool),
            )
            .map_err(io::Error::other)?;
        let Some((mid, file)) = row else {
            return Ok(None);
        };
        let (dir, id) = crate::body::locate(&self.maildir_root, user, &file)?;
        let store = crate::message_store::default_store();
        let raw = rt.block_on(store.fetch_indexed(&dir.path().to_string_lossy(), &id))?;
        Ok(raw.map(|raw| (mid, raw)))
    }
    fn file_junk(&self, user: &str, tid: &str) -> io::Result<bool> {
        Handle::current()
            .block_on(
                self.mailbox
                    .file_thread(user, tid, mailrs_mailbox::scope::Bucket::Junk),
            )
            .map(|count| count > 0)
            .map_err(io::Error::other)
    }
    fn delete_conversation(&self, user: &str, tid: &str) -> io::Result<()> {
        Handle::current()
            .block_on(super::handlers::thread::delete_for_good(self, user, tid))
            .map(|_| ())
            .map_err(|status| io::Error::other(status.to_string()))
    }
}
