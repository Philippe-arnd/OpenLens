//! What unhappy sessions have in common (#1085, D-181): everything
//! compared between them and the others ([`found`], for `insights` and
//! `tickets.draft`, #1149, D-218).
//!
//! The mood check's answers (#1083) split the people who answered over
//! the last [`DAYS`] days in two: those whose latest answer was *Not
//! great*, and those whose latest answer was *Okay* or *Great*. Each
//! person counts once, with the session of their latest answer, so the
//! groups are people and nobody weighs twice. What each session met
//! before its answer is compared between the two groups: an error group,
//! a failed request (those the visitor interrupted left out), a page
//! rated poor on a Web Vital, a feature used and, from the session's
//! recording, a friction: dead clicks, rage clicks, U-turns and corrected
//! fields (D-155). A friction is compared among the recorded sessions
//! only.
//!
//! Each comparison gives both shares, both group sizes and the
//! uncertainty, and carries up to [`EXAMPLES`] recorded *Not great*
//! sessions, for their replays and their digests. When there is none,
//! [`Readiness`] says why.

use std::collections::{BTreeMap, BTreeSet};

use serde::Serialize;

pub(crate) mod found;
pub(crate) mod read;

/// The window the answers are read over, in days.
pub const DAYS: i64 = 30;
/// The fewest people a measure of a feedback theme happened to before its
/// gap is called clear (`feedback_behaviour`).
pub const MIN_MET: i64 = 3;
/// The smallest gap called clear there: 10 points.
pub const MIN_GAP: f64 = 0.10;
/// The recorded *Not great* sessions a comparison carries.
pub const EXAMPLES: usize = 3;
/// The most people whose latest answer is read, the latest first.
pub const MAX_PEOPLE: usize = 5000;
/// The longest error message quoted, in characters.
const MAX_QUOTE: usize = 80;

/// One person's latest answer, and the session it was sent in.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct Answered {
    /// The session.
    pub session: String,
    /// The answer was *Not great*.
    pub not_great: bool,
    /// When it was sent, in ms since the epoch: what came later is not
    /// compared.
    pub at_ms: i64,
    /// The session's first event, in ms since the epoch: where the
    /// positions of its recording start.
    pub first_ms: i64,
}

/// One thing answered sessions met before their answer.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub(crate) struct Met {
    /// In words, for what is measured.
    pub name: String,
    /// Compared among the recorded sessions only: a friction.
    pub recorded: bool,
    /// The answered sessions that met it.
    pub sessions: BTreeSet<String>,
}

/// What the comparisons are computed from.
#[derive(Debug, Clone, Default)]
pub(crate) struct Sample {
    /// Each person's latest answer.
    pub answered: Vec<Answered>,
    /// The answered sessions whose recording was read.
    pub recorded: BTreeSet<String>,
    /// What the sessions met, by subject (`<family>:<what>`).
    pub met: BTreeMap<String, Met>,
}

/// What the `unhappy` comparisons rest on, and why there is none:
/// `readiness.unhappy` in `insights`.
#[derive(Debug, Clone, Default, PartialEq, Serialize)]
pub struct Readiness {
    /// People whose latest answer was *Not great*.
    pub not_great: i64,
    /// People whose latest answer was *Okay* or *Great*.
    pub others: i64,
    /// Of the *Not great* ones, those whose session's recording was read.
    pub recorded_not_great: i64,
    /// Of the others, those whose session's recording was read.
    pub recorded_others: i64,
    /// People needed on each side, recorded ones for a friction.
    pub needed: i64,
    /// Things compared.
    pub compared: usize,
    /// Why nothing is compared; none when something is.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub why: Option<String>,
}

/// A thing met before an answer, in words: `kind` and `what` as the
/// reads give them, and an error's message.
#[must_use]
pub(crate) fn name(kind: &str, what: &str, sample: Option<&str>) -> String {
    match kind {
        "error" => format!("Error {}", quote(sample.unwrap_or(what))),
        "request" => format!("Failed request {what}"),
        "vital" => {
            let (vital, place) = what.split_once(':').unwrap_or((what, "?"));
            format!("Poor {vital} on {place}")
        }
        "feature" => format!("Using {what}"),
        _ => what.to_owned(),
    }
}

/// `s` cut to [`MAX_QUOTE`] characters, quoted.
#[must_use]
pub(crate) fn quote(s: &str) -> String {
    let cut: String = s.chars().take(MAX_QUOTE).collect();
    serde_json::to_string(&cut).unwrap_or_default()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn names_say_what_was_met() {
        assert_eq!(
            name("error", "fp", Some("Cannot read x")),
            "Error \"Cannot read x\""
        );
        assert_eq!(
            name("request", "POST /api/items/N", None),
            "Failed request POST /api/items/N"
        );
        assert_eq!(name("vital", "LCP:editor", None), "Poor LCP on editor");
        assert_eq!(name("feature", "editor", None), "Using editor");
        let long = "x".repeat(200);
        assert_eq!(quote(&long).len(), MAX_QUOTE + 2);
    }
}
