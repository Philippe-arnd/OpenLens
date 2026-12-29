//! What a person read before they decided (#1227, D-325). An action carries
//! a mark of what it says, and a decision sends back the one it was taken
//! on: when the action says something else by then, nothing is stored.

use super::*;

/// The mark of what an action says: its title, its priority, the version
/// of the finding and the agent's proposal. The evidence of a missed goal
/// is not in it: it holds the value of the moment, which moves by itself.
pub(super) fn mark(f: &Finding, p: Option<&Proposal>) -> String {
    let said = (&f.title, f.priority, &f.written, p);
    short_hash(&serde_json::to_string(&said).unwrap_or_default())
}

/// Refuse a decision taken on something else than what the action says
/// `now`. A caller that sends no mark, as those from before 0.20, decides
/// on the action as it is.
pub(super) fn same(seen: Option<&str>, now: &str) -> Result<(), Error> {
    match seen.map(str::trim).filter(|s| !s.is_empty()) {
        Some(s) if s != now => Err(Error::Invalid(
            "The finding or its proposal changed since you read it, so nothing was saved. Read it again, then decide."
                .into(),
        )),
        _ => Ok(()),
    }
}
