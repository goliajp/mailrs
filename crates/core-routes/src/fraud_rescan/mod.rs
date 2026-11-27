//! Request and rule-pack validation for historical fraud rescans.
mod candidate;
pub use candidate::prepare;

/// What to do with a thread the checks flag.
#[derive(Debug, Clone, Copy, PartialEq, Eq, serde::Deserialize, Default)]
#[serde(rename_all = "lowercase")]
pub enum Action {
    /// Move it to Junk. Reversible, and the default.
    #[default]
    Junk,
    /// Unlink its maildir files. **There is no trash and nothing to
    /// restore from** — the same warning `delete-thread-confirm` puts
    /// in front of a person.
    Delete,
    /// Hold it: out of every ordinary list, into the review screen,
    /// nothing deleted. Writes the verdict too, so the screen can say
    /// which layer convicted.
    ///
    /// The transport layer of a re-scan's verdict is read from the
    /// `Authentication-Results` header the receiver wrote at the time
    /// — the receipt, not a re-derivation. Where there is no such
    /// header the layer says so rather than claiming a pass.
    Hold,
}

#[derive(serde::Deserialize)]
pub struct RescanQuery {
    /// Report without moving anything. **Default true.**
    #[serde(default = "yes")]
    pub dry_run: bool,
    #[serde(default)]
    pub skip: u64,
    #[serde(default = "default_limit")]
    pub limit: u64,
    #[serde(default = "default_pause_ms")]
    pub pause_ms: u64,
    /// Apply a Junk move, hold, or deletion.
    #[serde(default)]
    pub action: Action,
    /// The sha256 of a candidate pack, `candidate-<sha256>.lua` beside the
    /// active rules file: judge with it instead, dry, as the re-judge after
    /// activating it would (`action=hold`).
    #[serde(default)]
    pub candidate: Option<String>,
}

fn yes() -> bool {
    true
}
fn default_limit() -> u64 {
    500
}
fn default_pause_ms() -> u64 {
    50
}

mod sweep;
pub use sweep::walk;

use axum::{
    Json,
    extract::{Query, State},
    http::StatusCode,
    response::{IntoResponse, Response},
};
use std::{io, sync::Arc};

pub trait RescanHost: crate::screening_replay::ReplayMailbox + crate::rejudge::RejudgeHost {
    fn newest_raw(&self, user: &str, tid: &str) -> io::Result<Option<(String, Vec<u8>)>>;
    /// File existing messages without training a reader preference.
    fn file_junk(&self, user: &str, tid: &str) -> io::Result<bool>;
    fn delete_conversation(&self, user: &str, tid: &str) -> io::Result<()>;
}

pub async fn route<H: RescanHost>(
    State(state): State<Arc<H>>,
    Query(mut q): Query<RescanQuery>,
) -> Response {
    let (caller, request) = tokio::sync::oneshot::channel::<()>();
    let work = tokio::task::spawn_blocking(move || {
        let source = match prepare(&mut q) {
            Ok(source) => source,
            Err(e) => return (StatusCode::BAD_REQUEST, e).into_response(),
        };
        match walk(&state, &q, None, None, source.as_deref(), || {
            caller.is_closed()
        }) {
            Ok(answer) => Json(answer).into_response(),
            Err(error) => {
                tracing::error!(%error, "fraud rescan failed");
                StatusCode::INTERNAL_SERVER_ERROR.into_response()
            }
        }
    })
    .await;
    drop(request);
    work.unwrap_or_else(|e| {
        tracing::error!(%e, "fraud rescan task failed");
        StatusCode::INTERNAL_SERVER_ERROR.into_response()
    })
}

/// Whether `user` marked this message's sender not junk.
///
/// Without a store there is no list, so nothing is on it. A list that
/// exists but cannot be read counts as naming the sender, the same
/// direction as the reply-rotation check: be wrong towards the answer that
/// does not hide mail.
fn sender_whitelisted(conn: &mut Option<kevy_client::Connection>, user: &str, raw: &[u8]) -> bool {
    let Some(conn) = conn.as_mut() else {
        return false;
    };
    match mailrs_core_sidestate::families::sender_lists::whitelist(conn, user) {
        // the envelope sender is not kept with the message
        Ok(list) => {
            mailrs_inbound::sender_listed(&list, "", &mailrs_inbound::identity::from_address(raw))
        }
        Err(_) => true,
    }
}
