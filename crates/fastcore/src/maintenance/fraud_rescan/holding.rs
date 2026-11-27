//! Apply only the changes still needed after a replayed background batch.
use std::sync::Arc;

use crate::FastcoreState;

pub(crate) fn apply(
    state: &Arc<FastcoreState>,
    user: &str,
    tid: &str,
    mid: &str,
    verdict: &mailrs_inbound::FraudVerdict,
    source: &str,
) -> Result<bool, String> {
    mailrs_intake::rejudge::holding::apply(&**state, user, tid, mid, verdict, source)
}
