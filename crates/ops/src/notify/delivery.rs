//! What became of each firing notice, for the engine to retry the ones no
//! channel delivered, and what went over a channel's hourly budget.

use super::{Dispatcher, Message, Sent, Slot};

/// Notices a digest names by rule and object; the rest it only counts.
pub const MAX_LISTED: usize = 20;

/// The outcome of one firing notice. `delivered` is also true for a notice
/// not sent on purpose (filed, silenced, held for maintenance, over the
/// budget and counted in the digest, or no channel configured at all): only
/// a notice every channel that tried refused is false.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Outcome {
    pub rule: &'static str,
    pub object: String,
    pub delivered: bool,
    pub at: i64,
}

/// What the channels a message was handed to did with it.
#[derive(Debug, Clone, Copy, Default)]
pub(super) struct Tried {
    pub sent: bool,
    pub failed: bool,
    pub own_took: bool,
}

impl Tried {
    /// A channel took it, or none refused it.
    pub fn delivered(self) -> bool {
        self.sent || !self.failed
    }

    pub fn and(self, other: Tried) -> Tried {
        Tried {
            sent: self.sent || other.sent,
            failed: self.failed || other.failed,
            own_took: self.own_took || other.own_took,
        }
    }
}

impl Slot {
    /// `msg` went over this channel's budget: counted, and listed while
    /// there is room.
    pub(super) fn hold_back(&mut self, msg: &Message) {
        self.skipped += msg.notices.len().max(1);
        let room = MAX_LISTED.saturating_sub(self.held_back.len());
        self.held_back.extend(
            msg.notices
                .iter()
                .take(room)
                .map(|n| (n.rule, n.object.clone())),
        );
    }
}

impl Dispatcher {
    /// Record the outcome of the firing notices among `notices`.
    pub(super) fn settle(&mut self, notices: &[Sent], delivered: bool, at: i64) {
        let firing = notices.iter().filter(|n| n.kind == "firing");
        self.outcomes.extend(firing.map(|n| Outcome {
            rule: n.rule,
            object: n.object.clone(),
            delivered,
            at,
        }));
    }

    /// The outcomes recorded since the last call.
    pub fn take_outcomes(&mut self) -> Vec<Outcome> {
        std::mem::take(&mut self.outcomes)
    }
}
