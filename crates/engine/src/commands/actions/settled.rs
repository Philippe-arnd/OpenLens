//! What was already done about a goal that ended (D-381). It does not move
//! any more, so an action on it must not come back by itself.

use std::collections::BTreeSet;

use super::*;

/// The goals of a project that somebody acted on.
pub(crate) struct Settled {
    project: String,
    /// Approved, dismissed even when that is over, or filed.
    decided: BTreeSet<String>,
    /// Dismissed, or filed and concluded: nothing is left to do.
    over: BTreeSet<String>,
}

impl Settled {
    /// From what is stored.
    ///
    /// # Errors
    /// It cannot be read: that is not a project where nobody decided.
    pub(crate) fn read(meta: &Meta, project: &str) -> Result<Self, Error> {
        let tracked = read(meta, project)?;
        let tickets = tickets::read(meta, project)?;
        Ok(Self::of(project, &tracked, &tickets))
    }

    pub(super) fn of(project: &str, tracked: &[Tracked], tickets: &[Ticket]) -> Self {
        let mut out = Self {
            project: project.to_owned(),
            decided: BTreeSet::new(),
            over: BTreeSet::new(),
        };
        for t in tracked {
            if t.approved.is_some() || t.dismissed.is_some() {
                out.decided.insert(t.id.clone());
            }
            if t.dismissed.is_some() {
                out.over.insert(t.id.clone());
            }
        }
        for k in tickets {
            out.decided.insert(k.fp.clone());
            if k.outcome.is_some() {
                out.over.insert(k.fp.clone());
            }
        }
        out
    }

    /// A person decided on the goal `id`, or its issue is recorded.
    pub(crate) fn decided(&self, id: &str) -> bool {
        self.decided.contains(&id_of(&self.project, "goal", id))
    }

    /// Nothing is left to do about the goal `id`.
    pub(super) fn over(&self, id: &str) -> bool {
        self.over.contains(&id_of(&self.project, "goal", id))
    }
}

/// Whether `t` is about a goal and was dismissed for a time that is over.
/// Once the goal ended too, nothing brings that action back.
pub(super) fn left(t: &Tracked, ticket: Option<&Ticket>, today: NaiveDate) -> bool {
    t.finding.kind == "goal" && ticket.is_none() && t.dismissed.is_some() && !hidden(t, today)
}
