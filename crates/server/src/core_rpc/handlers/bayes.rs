//! Seed the shared spam classifier using the PostgreSQL mailbox and maildir.
use std::sync::Arc;

use axum::{
    Json,
    extract::State,
    http::StatusCode,
    response::{IntoResponse, Response},
};
use mailrs_core_sidestate::{
    NetKevy,
    families::{junk_corrections, screening},
};
use mailrs_mailbox::{
    pg::{Held, ThreadQuery},
    scope::{Bucket, Scope},
};
use mailrs_triage::spam;
use serde_json::json;

use crate::core_rpc::CoreRpcState;

// The empty-corpus check and the seed form one operation in the serving core.
static BOOTSTRAP: tokio::sync::Mutex<()> = tokio::sync::Mutex::const_new(());

pub async fn bootstrap(State(state): State<Arc<CoreRpcState>>) -> Result<Response, StatusCode> {
    let _guard = BOOTSTRAP.lock().await;
    let accounts = state.domain.list_accounts().await.map_err(|err| {
        tracing::error!(%err, "list accounts for spam training");
        StatusCode::INTERNAL_SERVER_ERROR
    })?;
    let storage = state.clone();
    let observations = tokio::task::spawn_blocking(move || {
        let mut conn = storage.net_conn().ok_or(StatusCode::SERVICE_UNAVAILABLE)?;
        let populated = spam::populated(&mut conn).map_err(|err| match err.kind() {
            std::io::ErrorKind::InvalidData => StatusCode::INTERNAL_SERVER_ERROR,
            _ => StatusCode::SERVICE_UNAVAILABLE,
        })?;
        if populated {
            return Ok(None);
        }
        screening::observations(&mut conn)
            .map(Some)
            .map_err(|_| StatusCode::SERVICE_UNAVAILABLE)
    })
    .await
    .map_err(|_| StatusCode::INTERNAL_SERVER_ERROR)??;
    let Some(observations) = observations else {
        return Ok((
            StatusCode::CONFLICT,
            Json(json!({"error": "corpus already populated"})),
        )
            .into_response());
    };
    let (mut spam_trained, mut ham_trained) = (0u64, 0u64);
    for account in &accounts {
        let user = &account.address;
        let mut judged = junk_corrections::user_junked_threads(&observations, user);
        let held = ThreadQuery {
            held: Held::Only,
            archived: None,
            ..ThreadQuery::all(user)
        };
        judged.extend(
            state
                .mailbox
                .thread_rows(&held)
                .await
                .map_err(super::failed("list held threads", user))?
                .into_iter()
                .map(|r| r.thread_id),
        );
        let mut spam_samples = 0;
        for id in &judged {
            spam_samples += u64::from(train(&state, user, id, true).await?);
        }
        spam_trained += spam_samples;
        if spam_samples == 0 {
            continue;
        }
        let inbox = ThreadQuery {
            scope: Scope::Bucket(Bucket::Inbox),
            archived: None,
            limit: Some(spam_samples as i64),
            ..ThreadQuery::all(user)
        };
        for row in state
            .mailbox
            .thread_rows(&inbox)
            .await
            .map_err(super::failed("sample inbox", user))?
        {
            if !judged.contains(&row.thread_id) {
                ham_trained += u64::from(train(&state, user, &row.thread_id, false).await?);
            }
        }
    }
    Ok(Json(json!({"accounts": accounts.len(), "spam_trained": spam_trained, "ham_trained": ham_trained})).into_response())
}

async fn train(
    state: &Arc<CoreRpcState>,
    user: &str,
    id: &str,
    is_spam: bool,
) -> Result<bool, StatusCode> {
    let raws = state
        .mailbox
        .thread_raw_messages(user, id, &state.maildir_root)
        .await
        .map_err(super::failed("read mail for training", user))?;
    if raws.is_empty() {
        return Ok(false);
    }
    let state = state.clone();
    let id = id.to_owned();
    tokio::task::spawn_blocking(move || {
        let mut conn = state.net_conn().ok_or(StatusCode::SERVICE_UNAVAILABLE)?;
        spam::seed_sample(&mut conn, &id, &raws, is_spam)
            .map_err(|_| StatusCode::SERVICE_UNAVAILABLE)
    })
    .await
    .map_err(|_| StatusCode::INTERNAL_SERVER_ERROR)?
}

// The shared rebuild calls these methods on its blocking worker. SQL
// futures run on the core runtime while the worker waits for each result.
impl mailrs_core_routes::bayes_rebuild::RebuildMailbox for CoreRpcState {
    fn users(&self) -> std::io::Result<Vec<String>> {
        let rows = tokio::runtime::Handle::current()
            .block_on(self.domain.list_accounts())
            .map_err(|error| std::io::Error::other(error.to_string()))?;
        Ok(rows.into_iter().map(|a| a.address).collect())
    }

    fn held(&self, user: &str) -> std::io::Result<std::collections::BTreeSet<String>> {
        let query = ThreadQuery {
            held: Held::Only,
            archived: None,
            ..ThreadQuery::all(user)
        };
        let rows = tokio::runtime::Handle::current()
            .block_on(self.mailbox.thread_rows(&query))
            .map_err(std::io::Error::other)?;
        Ok(rows.into_iter().map(|r| r.thread_id).collect())
    }

    fn owners(&self, tid: &str) -> std::io::Result<Vec<String>> {
        tokio::runtime::Handle::current()
            .block_on(self.mailbox.thread_readers(tid))
            .map_err(std::io::Error::other)
    }

    fn raw(&self, user: &str, tid: &str) -> std::io::Result<Vec<Vec<u8>>> {
        tokio::runtime::Handle::current()
            .block_on(
                self.mailbox
                    .thread_raw_messages(user, tid, &self.maildir_root),
            )
            .map_err(std::io::Error::other)
    }
}
