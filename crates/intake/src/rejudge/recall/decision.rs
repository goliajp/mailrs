//! The choice and first operator survive a restart independently of the
//! final batch state. Another operator may finish only the recorded choice.
use super::{Refused, RejudgeStore};
use mailrs_core_api::method::admin::PendingBatchDecision;
use serde::{Deserialize, Serialize};
use std::io;

const KEY: &str = "rejudge:decisions";

#[derive(Serialize, Deserialize)]
pub(super) struct Record {
    pub(super) decision: PendingBatchDecision,
    actor: String,
}

pub(super) fn read<S: RejudgeStore>(store: &S, observation: &str) -> io::Result<Option<Record>> {
    store
        .state_hget(KEY, observation)?
        .map(|raw| serde_json::from_slice(&raw).map_err(io::Error::from))
        .transpose()
}

pub(super) fn claim<S: RejudgeStore>(
    store: &S,
    observation: &str,
    decision: PendingBatchDecision,
    actor: &str,
) -> Result<(), Refused> {
    let raw = serde_json::to_string(&Record {
        decision,
        actor: actor.to_owned(),
    })
    .map_err(|e| Refused::Storage(e.to_string()))?;
    if store
        .state_hset_if_absent(KEY, observation, &raw)
        .map_err(|e| Refused::Storage(e.to_string()))?
    {
        return Ok(());
    }
    let existing = read(store, observation)
        .map_err(|e| Refused::Storage(e.to_string()))?
        .ok_or_else(|| Refused::Storage("recorded batch decision missing".into()))?;
    if existing.decision == decision {
        Ok(())
    } else {
        Err(Refused::Conflict)
    }
}
