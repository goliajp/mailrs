//! Pooled blocking connections to the shared kevy-server.
//!
//! Connections open on demand and requests rotate between slots. A read-only
//! ping verifies a reused connection before the caller runs. A disconnect
//! retires other sockets from the same generation. A caller may change data
//! or consume a credential, so its operation is never replayed.

use std::io;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Mutex, OnceLock};

use kevy_client::Connection;

/// Eight, matching `receiver`'s. Enough that concurrent handlers do not
/// queue on one socket, small enough that an idle process is not holding a
/// pile of them open.
const POOL_SIZE: usize = 8;

struct Pool {
    url: String,
    slots: Vec<Mutex<Option<(usize, Connection)>>>,
    next: AtomicUsize,
    generation: AtomicUsize,
}

/// One pool per process, built on first use from `MAILRS_KEVY_URL`.
///
/// The URL is read once. It does not change while a process runs, and
/// re-reading it per call was part of what made the old helper look cheap.
fn pool() -> Option<&'static Pool> {
    static POOL: OnceLock<Option<Pool>> = OnceLock::new();
    POOL.get_or_init(|| {
        let url = std::env::var("MAILRS_KEVY_URL").ok()?;
        let mut slots = Vec::with_capacity(POOL_SIZE);
        for _ in 0..POOL_SIZE {
            slots.push(Mutex::new(None));
        }
        Some(Pool {
            url,
            slots,
            next: AtomicUsize::new(0),
            generation: AtomicUsize::new(0),
        })
    })
    .as_ref()
}

/// Whether this process has a network kevy configured at all.
///
/// Callers that answer differently without one branch on this rather than
/// on an error.
pub fn configured() -> bool {
    pool().is_some()
}

/// Run `f` against a pooled connection, synchronously.
///
/// **Blocking.** Call it from `spawn_blocking`, or from `block_in_place` on a
/// multi-thread runtime — `with_kevy` in `handlers::kevy_util` does the
/// latter and is what handlers should use.
///
/// On any error from `f` the connection is dropped, so the next call through
/// that slot reopens. A poisoned mutex is recovered rather than propagated: a
/// panic inside one closure must not wedge a slot for the process's life.
pub fn with_conn<F, T>(f: F) -> io::Result<T>
where
    F: FnOnce(&mut Connection) -> io::Result<T>,
{
    let p = pool()
        .ok_or_else(|| io::Error::new(io::ErrorKind::NotFound, "MAILRS_KEVY_URL is unset"))?;
    p.run(f)
}

impl Pool {
    fn run<T>(&self, f: impl FnOnce(&mut Connection) -> io::Result<T>) -> io::Result<T> {
        let idx = self.next.fetch_add(1, Ordering::Relaxed) % self.slots.len();
        let mut slot = self.slots[idx].lock().unwrap_or_else(|e| e.into_inner());
        let generation = self.generation.load(Ordering::Acquire);
        if let Some((opened, conn)) = slot.as_mut() {
            if *opened != generation {
                *slot = None;
            } else if conn.ping().is_err() {
                self.retire(generation);
                *slot = None;
            }
        }
        if slot.is_none() {
            let generation = self.generation.load(Ordering::Acquire);
            *slot = Some((generation, Connection::connect(&self.url)?));
        }
        let (opened, conn) = slot.as_mut().expect("connection is open");
        match f(conn) {
            Ok(value) => {
                mailrs_ops_report::kevy_contact();
                Ok(value)
            }
            Err(error) => {
                if matches!(
                    error.kind(),
                    io::ErrorKind::UnexpectedEof
                        | io::ErrorKind::BrokenPipe
                        | io::ErrorKind::ConnectionReset
                        | io::ErrorKind::ConnectionAborted
                ) {
                    self.retire(*opened);
                }
                *slot = None;
                Err(error)
            }
        }
    }

    fn retire(&self, generation: usize) {
        let _ = self.generation.compare_exchange(
            generation,
            generation.wrapping_add(1),
            Ordering::AcqRel,
            Ordering::Acquire,
        );
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::net::TcpListener;

    #[test]
    fn checked_use_replaces_dead_connections_before_the_operation() {
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let url = format!("kevy://{}", listener.local_addr().unwrap());
        let slots = (0..2)
            .map(|_| {
                let connection = Connection::connect(&url).unwrap();
                let (peer, _) = listener.accept().unwrap();
                drop(peer);
                Mutex::new(Some((0, connection)))
            })
            .collect();
        drop(listener);
        let mut pool = Pool {
            url: "mem://pool-after-restart".into(),
            slots,
            next: AtomicUsize::new(0),
            generation: AtomicUsize::new(0),
        };

        pool.run(|c| Ok(c.set(b"session", b"active")?)).unwrap();
        let session = pool.run(|c| Ok(c.get(b"session")?)).unwrap();
        assert_eq!(session.as_deref(), Some(b"active".as_slice()));

        // A failed operation must never be repeated on another connection.
        assert!(
            pool.run(|_| Err::<(), _>(io::ErrorKind::ConnectionReset.into()))
                .is_err()
        );
        pool.url = url;
        assert!(
            pool.run(|_| -> io::Result<()> { panic!("store unavailable") })
                .is_err()
        );
    }
}
