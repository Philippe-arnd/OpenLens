//! The learning log (#1146, D-211): what the owner or their agent said a
//! change did, read from the findings on the tickets (D-209). OpenLens
//! concludes nothing. What it judged before 0.19 stays as it was stored,
//! marked as judged by OpenLens.

use openlens_meta::Meta;
use serde::{Deserialize, Serialize};

use super::{Error, Ticket};
use crate::findings::{self, Finding, Kind, NOT_ENOUGH};

/// The metric moved the right way.
pub const IMPROVED: &str = "improved";
/// The metric moved the wrong way.
pub const WORSE: &str = "worse";
/// The change did not move it.
pub const NO_CHANGE: &str = "no_change";
/// OpenLens's own word before 0.19: no change beyond normal variation, or
/// nothing to judge on. Outcomes stored before D-108 as `no effect` read as
/// it.
pub const INCONCLUSIVE: &str = "inconclusive";
/// Who judged the outcomes stored before 0.19.
pub const OPENLENS: &str = "OpenLens";

/// Who said what a change did, and when.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Concluded {
    /// The finding's author, or [`OPENLENS`] for an outcome judged before
    /// 0.19.
    pub by: String,
    /// When (RFC 3339, UTC); none for an outcome judged before 0.19.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub at: Option<String>,
    /// The finding, as its id and its version.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub finding: Option<(i64, i64)>,
    /// The days its numbers cover (`2026-12-10 to 2026-12-28`).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub days: Option<String>,
    /// Stored with the ticket: judged before 0.19, or of a ticket another
    /// one has replaced. Otherwise it is read from the finding each time.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub kept: bool,
}

impl Concluded {
    /// Who and when: `by agent "wiring", 27 Dec 2026`.
    #[must_use]
    pub fn byline(&self) -> String {
        match &self.at {
            Some(at) => format!("by {}, {}", self.by, findings::day(at)),
            None => format!("judged by {}, before 0.19", self.by),
        }
    }
}

/// The tickets as stored, without the findings on them. Outcomes judged
/// before 0.19 are marked as OpenLens's.
fn rows(meta: &Meta, project: &str) -> Result<Vec<Ticket>, Error> {
    let json = meta
        .project_setting(project, "tickets")
        .map_err(|e| Error::Storage(e.to_string()))?;
    let mut all: Vec<Ticket> = match json.as_deref().filter(|j| !j.is_empty()) {
        Some(j) => serde_json::from_str(j)
            .map_err(|e| Error::Storage(format!("the recorded tickets cannot be read: {e}")))?,
        None => Vec::new(),
    };
    read_old(&mut all);
    Ok(all)
}

/// [`rows`], for what has no way to say that they could not be read: none
/// then.
pub(crate) fn stored(meta: &Meta, project: &str) -> Vec<Ticket> {
    rows(meta, project).unwrap_or_default()
}

/// The tickets, each with what the finding on it says.
#[must_use]
pub fn load(meta: &Meta, project: &str) -> Vec<Ticket> {
    let mut all = stored(meta, project);
    if all.iter().any(|t| t.outcome.is_none()) {
        // Findings that cannot be read leave the tickets as not concluded:
        // nothing is written from it.
        let found = findings::on_tickets(meta, project).unwrap_or_default();
        attach(&mut all, &found);
    }
    all
}

/// [`load`], for a place that can say what was not read.
///
/// # Errors
/// The tickets or the findings on them cannot be read: that is not a
/// project without tickets, nor one where nobody concluded.
pub(crate) fn read(meta: &Meta, project: &str) -> Result<Vec<Ticket>, Error> {
    let mut all = rows(meta, project)?;
    if all.iter().any(|t| t.outcome.is_none()) {
        let found = findings::on_tickets(meta, project).map_err(Error::Storage)?;
        attach(&mut all, &found);
    }
    Ok(all)
}

/// Mark the outcomes OpenLens judged, and read their old word.
pub(super) fn read_old(all: &mut [Ticket]) {
    for t in all {
        let Some(o) = t.outcome.as_mut() else {
            continue;
        };
        if o.0 == "no effect" {
            o.0 = INCONCLUSIVE.to_owned();
        }
        if t.concluded.is_none() {
            t.concluded = Some(Concluded {
                by: OPENLENS.to_owned(),
                at: None,
                finding: None,
                days: None,
                kept: true,
            });
        }
    }
}

/// Give each ticket without an outcome the finding written on it, the
/// latest first in `found` (pure). A closed finding still counts: what was
/// learned stays. One its fingerprint already had when the ticket was
/// recorded is about the ticket before it.
pub(super) fn attach(all: &mut [Ticket], found: &[Finding]) {
    for t in all.iter_mut().filter(|t| t.outcome.is_none()) {
        let on = found
            .iter()
            .filter(|f| f.kind == Kind::Ticket && f.subject == t.fp)
            .find(|f| Some((f.id, f.versions_count)) > t.seen_finding);
        let Some(f) = on else { continue };
        let said = &f.latest.said;
        t.outcome = Some((said.conclusion.clone(), said.reason.clone()));
        t.concluded = Some(Concluded {
            by: f.latest.author.clone(),
            at: Some(f.latest.at.clone()),
            finding: Some((f.id, f.versions_count)),
            days: said.numbers.iter().find_map(|n| n.days.clone()),
            kept: false,
        });
    }
}

/// Change the tickets as they are now, with what the findings on them say,
/// and store them, with no other write in between. Tickets or findings that
/// cannot be read change nothing: the ones stored would be lost.
///
/// # Errors
/// `change`'s own, or what cannot be read or stored, in words.
pub(super) fn edit<T>(
    meta: &Meta,
    project: &str,
    change: impl FnOnce(&mut Vec<Ticket>) -> Result<T, String>,
) -> Result<T, String> {
    let found = findings::on_tickets(meta, project)?;
    let edited = |json: Option<String>| -> Result<(String, T), String> {
        let mut all: Vec<Ticket> = match json.as_deref().filter(|j| !j.is_empty()) {
            Some(j) => serde_json::from_str(j).map_err(|e| {
                format!("the recorded tickets cannot be read, nothing was changed: {e}")
            })?,
            None => Vec::new(),
        };
        read_old(&mut all);
        attach(&mut all, &found);
        let out = change(&mut all)?;
        Ok((written(&all)?, out))
    };
    meta.edit_project_setting(project, "tickets", edited)
        .map_err(|e| e.to_string())?
}

/// Store `all` as the project's tickets.
#[cfg(test)]
pub(super) fn save(meta: &Meta, project: &str, all: &[Ticket]) {
    if let Ok(j) = written(all) {
        let _ = meta.set_project_setting(project, "tickets", &j);
    }
}

/// The tickets as stored. What was read from a finding is not kept twice.
fn written(all: &[Ticket]) -> Result<String, String> {
    let kept: Vec<Ticket> = all
        .iter()
        .cloned()
        .map(|mut t| {
            if t.concluded.as_ref().is_some_and(|c| !c.kept) {
                t.outcome = None;
                t.concluded = None;
            }
            t
        })
        .collect();
    serde_json::to_string(&kept).map_err(|e| e.to_string())
}

/// What the concluded tickets came to.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
pub struct Learning {
    /// Tickets with a conclusion (`no metric` was not one).
    pub measured: usize,
    /// Of those, the ones that `improved`.
    pub improved: usize,
    /// The ones that got `worse`.
    pub worse: usize,
    /// The others: `no_change`, `not_enough_evidence`, and `inconclusive`
    /// from before 0.19.
    pub inconclusive: usize,
    /// Of the measured ones, those OpenLens judged before 0.19.
    pub judged_by_openlens: usize,
}

impl Learning {
    /// Count the conclusions of `tickets` (pure).
    #[must_use]
    pub fn of(tickets: &[Ticket]) -> Self {
        let count = |words: &[&str]| {
            tickets
                .iter()
                .filter_map(|t| t.outcome.as_ref())
                .filter(|o| words.contains(&o.0.as_str()))
                .count()
        };
        let (improved, worse) = (count(&[IMPROVED]), count(&[WORSE]));
        let inconclusive = count(&[NO_CHANGE, NOT_ENOUGH, INCONCLUSIVE]);
        Self {
            measured: improved + worse + inconclusive,
            improved,
            worse,
            inconclusive,
            judged_by_openlens: tickets
                .iter()
                .filter(|t| t.outcome.as_ref().is_some_and(|o| o.0 != "no metric"))
                .filter(|t| t.concluded.as_ref().is_some_and(|c| c.finding.is_none()))
                .count(),
        }
    }
}
