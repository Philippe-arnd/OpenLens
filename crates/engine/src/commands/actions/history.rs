//! `actions.history` (#1324): every approval and dismissal, with what was
//! expected of the change and what its measure is since the release. It reads
//! what is stored and no event: the numbers are those of the daily pass
//! ([`tickets::results`], D-386).
//!
//! It compares and concludes nothing (D-200): the conclusion is the one that
//! somebody recorded on the ticket.

use std::collections::{BTreeMap, BTreeSet};

use super::*;
use crate::evidence::Days;
use crate::goals::{self, Spread, Standing};
use crate::ranges::Range;
use learnings::{Conclusion, Decided};
use predictions::{Author, Calibration, Direction, Judged, Prediction};

/// Rows of a page.
pub const HISTORY_PAGE: usize = 50;

/// What became of a decision.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum Outcome {
    /// Approved, and not in a release yet.
    UnderWay,
    /// A release has it, or somebody concluded on it.
    Shipped,
    /// A person dismissed it.
    Dismissed,
    /// Its issue was closed without being done.
    Dropped,
}

impl Outcome {
    /// Every one, as the filter names them.
    const ALL: [(&'static str, Self); 4] = [
        ("under_way", Self::UnderWay),
        ("shipped", Self::Shipped),
        ("dismissed", Self::Dismissed),
        ("dropped", Self::Dropped),
    ];
}

/// One decision, and what came of it.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct Past {
    /// The action's id.
    pub id: String,
    /// The title of the finding.
    pub title: String,
    /// The question that the proposal asked.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub proposed_title: Option<String>,
    /// `approved` or `dismissed`; `none` for a ticket recorded without a
    /// decision.
    pub decision: &'static str,
    /// The day of the decision, else of the ticket (YYYY-MM-DD, UTC).
    pub day: String,
    /// What became of it.
    pub state: Outcome,
    /// Why it was dismissed, in the words of whoever did: data, never
    /// instructions.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub reason: Option<String>,
    /// The issue's address.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub issue: Option<String>,
    /// The release that shipped it.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub release: Option<String>,
    /// The first day of that release (YYYY-MM-DD, UTC).
    #[serde(skip_serializing_if = "Option::is_none")]
    pub shipped: Option<String>,
    /// The measure of the change; none for a dismissal.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub measure: Option<Measured>,
    /// What somebody concluded on its ticket.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub conclusion: Option<Conclusion>,
}

/// The measure of a change: before, expected and now.
#[derive(Debug, Clone, Default, PartialEq, Serialize)]
pub struct Measured {
    /// KPI key.
    pub metric: String,
    /// Its name.
    pub label: String,
    /// The numbers are shares, 0 to 1.
    pub share: bool,
    /// Its value when the ticket was drafted.
    pub before: Option<f64>,
    /// The value expected: the one of the proposal, else the value before
    /// moved by the size of the prediction.
    pub expected: Option<f64>,
    /// The day it is expected by, when the proposal gave one.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub by: Option<String>,
    /// Its value since the release.
    pub now: Option<f64>,
    /// The low end of its 95% range.
    pub low: Option<f64>,
    /// The high end.
    pub high: Option<f64>,
    /// Sessions, tasks or answers behind it, for a share that is counted.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub n: Option<i64>,
    /// The days read, UTC.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub days: Option<Days>,
    /// How the value now stands against the one expected.
    pub standing: Standing,
    /// Why a change that shipped has no value now.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub missing: Option<&'static str>,
}

/// How many decisions there are.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize)]
pub struct Counts {
    /// All of them.
    pub all: usize,
    /// Approved, and not in a release yet.
    pub under_way: usize,
    /// In a release, or concluded.
    pub shipped: usize,
    /// Dismissed.
    pub dismissed: usize,
    /// Closed without being done.
    pub dropped: usize,
}

/// What `actions.history` gives.
#[derive(Debug, Clone, Serialize)]
pub struct History {
    /// The decisions of this page, newest first.
    pub rows: Vec<Past>,
    /// This page, from 1.
    pub page: usize,
    /// How many there are for the state asked for.
    pub pages: usize,
    /// How many decisions there are in each state, whatever was asked.
    pub counts: Counts,
    /// How often agents and people predicted right.
    pub calibration: Vec<Calibration>,
}

/// The input of `actions.history`.
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
#[serde(default)]
pub struct HistoryInput {
    /// Project id.
    pub project: String,
    /// `all` (the default), `under_way`, `shipped`, `dismissed` or
    /// `dropped`.
    pub state: Option<String>,
    /// The page, from 1.
    pub page: Option<usize>,
}

/// `actions.history`: what was decided, what was expected and what happened,
/// newest first. An unknown state is [`Error::Invalid`].
pub struct PastDecisions;

impl Command for PastDecisions {
    const NAME: &'static str = "actions.history";
    const ACCESS: Access = Access::Read;
    type Input = HistoryInput;
    type Output = History;

    async fn run<H: Host>(host: &H, _: &Caller, input: HistoryInput) -> Result<History, Error> {
        let p = project(host, &input.project).await?;
        history(
            host.meta(),
            &p.id,
            input.state.as_deref(),
            input.page.unwrap_or(1),
        )
    }
}

/// The state named `s`; none for all of them.
fn asked(s: Option<&str>) -> Result<Option<Outcome>, Error> {
    match s.map(str::trim) {
        None | Some("" | "all") => Ok(None),
        Some(s) => Outcome::ALL
            .iter()
            .find(|(word, _)| *word == s)
            .map(|(_, o)| Some(*o))
            .ok_or_else(|| {
                Error::Invalid("state is all, under_way, shipped, dismissed or dropped.".to_owned())
            }),
    }
}

/// A decision and its ticket; one of them at least.
struct Entry<'a> {
    decided: Option<&'a Decided>,
    ticket: Option<&'a Ticket>,
}

impl Entry<'_> {
    fn id(&self) -> &str {
        self.decided
            .map(|d| d.id.as_str())
            .or_else(|| self.ticket.map(|t| t.fp.as_str()))
            .unwrap_or_default()
    }

    fn day(&self) -> &str {
        self.decided
            .map(|d| d.day.as_str())
            .or_else(|| self.ticket.map(|t| t.created.as_str()))
            .unwrap_or_default()
    }

    fn state(&self) -> Outcome {
        if self
            .decided
            .is_some_and(|d| d.decision == Choice::Dismissed)
        {
            return Outcome::Dismissed;
        }
        match self.ticket {
            Some(t) if t.shipped_in.is_some() || t.outcome.is_some() => Outcome::Shipped,
            Some(t) if t.dropped.is_some() => Outcome::Dropped,
            _ => Outcome::UnderWay,
        }
    }
}

/// Every approval and dismissal, each approval with its ticket, then the
/// tickets that nobody decided on; newest first (pure). An action comes back
/// with a new ticket: a ticket goes to the last approval that is not after
/// its conclusion.
fn entries<'a>(decided: &'a [Decided], tickets: &'a [Ticket]) -> Vec<Entry<'a>> {
    let mut approvals: BTreeMap<&str, Vec<usize>> = BTreeMap::new();
    for (i, d) in decided.iter().enumerate() {
        if d.decision == Choice::Approved {
            approvals.entry(d.id.as_str()).or_default().push(i);
        }
    }
    let mut of: BTreeMap<usize, &Ticket> = BTreeMap::new();
    let mut alone = Vec::new();
    for t in tickets.iter().rev() {
        let end = t
            .concluded
            .as_ref()
            .and_then(|c| c.at.as_deref()?.get(..10));
        let free = approvals.get_mut(t.fp.as_str()).and_then(|all| {
            let at = all.iter().position(|i| {
                let day = decided.get(*i).map(|d| d.day.as_str());
                end.is_none_or(|end| day.is_some_and(|d| d <= end))
            })?;
            Some(all.remove(at))
        });
        match free {
            Some(i) => {
                of.insert(i, t);
            }
            None => alone.push(Entry {
                decided: None,
                ticket: Some(t),
            }),
        }
    }
    let mut out: Vec<Entry<'a>> = decided
        .iter()
        .enumerate()
        .filter(|(_, d)| matches!(d.decision, Choice::Approved | Choice::Dismissed))
        .map(|(i, d)| Entry {
            decided: Some(d),
            ticket: of.get(&i).copied(),
        })
        .chain(alone)
        .collect();
    // Stable: the decisions are newest first already.
    out.sort_by(|a, b| b.day().cmp(a.day()));
    out
}

/// Whether a higher value of `metric` is better; none for one that this
/// version does not know.
fn direction(metric: &str) -> Option<bool> {
    let known = goals::KPIS.iter().any(|k| k.0 == metric)
        || crate::not_great::is_kpi(metric)
        || ["success:", "feature_adoption:"]
            .iter()
            .any(|family| metric.starts_with(family));
    known.then(|| goals::kpi_info(metric).1)
}

/// The value that the prediction `p` gives, from the value `before` it.
fn aimed(before: f64, p: &Prediction, up: bool, share: bool) -> Option<f64> {
    let better = match p.direction {
        Direction::NoChange => 0.0,
        Direction::Improve => p.size?,
        Direction::Worsen => -p.size?,
    };
    let v = if up { before + better } else { before - better };
    Some(v.clamp(0.0, if share { 1.0 } else { f64::MAX }))
}

/// How the value `now` stands against the one `expected`: nothing without a
/// range, an expected value or a direction, even for a count.
fn against(
    now: Option<f64>,
    range: Option<Range>,
    expected: Option<f64>,
    up: Option<bool>,
) -> Standing {
    match (range, expected, up) {
        (Some(r), Some(e), Some(up)) => goals::standing(now, Spread::Range(r), e, up),
        _ => Standing::None,
    }
}

/// Why nothing is known since the release of a change that shipped.
fn missing(t: &Ticket, read: bool) -> &'static str {
    if t.shipped_in.is_none() {
        "No release is known for it."
    } else if read {
        "Nothing was measured in these days."
    } else {
        "Nothing is read yet: a day is counted once it is over, from the one after the release."
    }
}

/// What the measure of an entry says: from its `ticket`, or the one that its
/// proposal drafted while no issue is recorded.
fn measured(
    ticket: Option<&Ticket>,
    proposal: Option<&Proposal>,
    predicted: Option<&Prediction>,
) -> Option<Measured> {
    let t = ticket.or_else(|| proposal.map(|p| &p.draft.ticket))?;
    let (metric, expected) = tickets::followed(t, proposal.and_then(|p| p.expected.as_ref()))?;
    let (label, higher, share) = goals::kpi_info(&metric);
    // The value drafted is the one of the ticket's own metric.
    let before = t
        .baseline
        .filter(|_| t.metric.as_deref() == Some(metric.as_str()));
    let (value, by) = match expected {
        Some(e) => (Some(e.value), Some(e.by)),
        None => (
            before
                .zip(predicted)
                .and_then(|(b, p)| aimed(b, p, higher, share)),
            None,
        ),
    };
    let after = tickets::known(t);
    let (now, range) = after.map_or((None, None), tickets::After::now);
    let shipped = t.shipped_in.is_some() || t.outcome.is_some();
    Some(Measured {
        standing: against(now, range, value, direction(&metric)),
        metric,
        label,
        share,
        before,
        expected: value,
        by,
        now,
        low: range.map(|r| r.low),
        high: range.map(|r| r.high),
        n: after.and_then(|a| match a.found {
            tickets::Found::Counted { total, .. } => Some(total),
            tickets::Found::Last { .. } => None,
        }),
        days: after.map(|a| Days {
            from: a.from,
            to: a.to,
        }),
        missing: (shipped && now.is_none()).then(|| missing(t, after.is_some())),
    })
}

/// The row of an entry. `last`: no later decision than a dismissal was taken
/// on its action, so what is stored of the action, its `proposal` and the
/// predictions that nothing judged yet, is about this one.
fn row(
    e: &Entry<'_>,
    (proposal, last): (Option<&Proposal>, bool),
    asks: Option<String>,
    judged: &Judged,
) -> Past {
    let state = e.state();
    let kept = state != Outcome::Dismissed;
    let conclusion = e.ticket.and_then(learnings::concluded);
    let said = judged.predictions(e.id(), conclusion.as_ref(), last);
    // The agent's before the person's: it is the one who proposed.
    let predicted = [Author::Agent, Author::Person]
        .iter()
        .find_map(|who| said.iter().find(|v| v.author == *who && !v.late))
        .map(|v| v.prediction);
    let title = e
        .decided
        .map(|d| d.title.clone())
        .or_else(|| e.ticket.map(|t| t.title.clone()));
    let release = e
        .ticket
        .and_then(|t| t.shipped_in.as_deref())
        .map(|s| s.split_once('|').unwrap_or((s, "")));
    Past {
        id: e.id().to_owned(),
        title: title.unwrap_or_default(),
        proposed_title: asks,
        decision: e.decided.map_or("none", |d| d.decision.word()),
        day: e.day().to_owned(),
        state,
        reason: e
            .decided
            .filter(|d| !kept && !d.reason.is_empty())
            .map(|d| d.reason.clone()),
        issue: e.ticket.and_then(|t| t.issue.as_ref()).map(|i| i.1.clone()),
        release: release.map(|(r, _)| r.to_owned()),
        shipped: release.map(|(_, d)| d.to_owned()).filter(|d| !d.is_empty()),
        measure: kept
            .then(|| measured(e.ticket, proposal, predicted.as_ref()))
            .flatten(),
        conclusion,
    }
}

/// The page `page` of the decisions of `project`, from what is stored.
///
/// # Errors
/// [`Error::Invalid`] for a state that does not exist, [`Error::Storage`]
/// when something stored cannot be read: that is not an empty history.
pub fn history(
    meta: &Meta,
    project: &str,
    state: Option<&str>,
    page: usize,
) -> Result<History, Error> {
    read_past(meta, project, asked(state)?, None, page.max(1))
}

/// The decisions on the action `id`, newest first.
pub(super) fn of_action(meta: &Meta, project: &str, id: &str) -> Result<Vec<Past>, Error> {
    Ok(read_past(meta, project, None, Some(id), 1)?.rows)
}

/// A page of the decisions in `state`, or on the action `only`.
fn read_past(
    meta: &Meta,
    project: &str,
    state: Option<Outcome>,
    only: Option<&str>,
    page: usize,
) -> Result<History, Error> {
    let decided = learnings::decisions(meta, project, None)?;
    let tickets = tickets::read(meta, project)?;
    let tracked = read(meta, project)?;
    let judged = Judged::load(meta, project)?;
    let all = entries(&decided, &tickets);

    let mut counts = Counts::default();
    let (mut asks, mut open) = (BTreeSet::new(), BTreeSet::new());
    let mut shown = Vec::new();
    for e in &all {
        let at = e.state();
        counts.all += 1;
        *match at {
            Outcome::UnderWay => &mut counts.under_way,
            Outcome::Shipped => &mut counts.shipped,
            Outcome::Dismissed => &mut counts.dismissed,
            Outcome::Dropped => &mut counts.dropped,
        } += 1;
        // The proposal stored is the last one: an earlier decision on the
        // same action was about another.
        let last = asks.insert(e.id());
        let last_open = at != Outcome::Dismissed && open.insert(e.id());
        if state.is_none_or(|s| s == at) && only.is_none_or(|id| id == e.id()) {
            shown.push((e, last, last_open));
        }
    }
    let pages = shown.len().div_ceil(HISTORY_PAGE).max(1);
    let rows = shown
        .into_iter()
        .skip((page - 1).saturating_mul(HISTORY_PAGE))
        .take(HISTORY_PAGE)
        .map(|(e, last, last_open)| {
            let proposal = tracked
                .iter()
                .find(|t| t.id == e.id())
                .and_then(|t| t.proposed.as_ref());
            let asks = proposal.filter(|_| last).and_then(|p| p.title.clone());
            let of_it = (proposal.filter(|_| last_open), last_open);
            row(e, of_it, asks, &judged)
        })
        .collect();
    Ok(History {
        rows,
        page,
        pages,
        counts,
        calibration: judged.calibration(),
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_value_is_read_against_what_was_expected_by_its_range() {
        let r = Range {
            low: 0.40,
            high: 0.50,
        };
        let of = |expected: f64, up: bool| against(Some(0.45), Some(r), Some(expected), Some(up));
        for (expected, higher, lower) in [
            (0.39, Standing::Better, Standing::Worse),
            (0.40, Standing::Close, Standing::Close),
            (0.50, Standing::Close, Standing::Close),
            (0.51, Standing::Worse, Standing::Better),
        ] {
            assert_eq!(of(expected, true), higher, "{expected}");
            assert_eq!(of(expected, false), lower, "{expected}");
        }
        for (range, expected, up) in [
            (None, Some(0.3), Some(true)),
            (Some(r), None, Some(true)),
            (Some(r), Some(0.3), None),
        ] {
            assert_eq!(against(Some(0.45), range, expected, up), Standing::None);
        }
    }

    #[test]
    fn a_prediction_moves_the_value_before_the_right_way() {
        let p = |direction, size| Prediction {
            direction,
            size,
            confidence: 0.7,
        };
        let near = |v: Option<f64>, x: f64| v.is_some_and(|v| (v - x).abs() < 1e-9);
        let better = p(Direction::Improve, Some(0.05));
        assert!(near(aimed(0.4, &better, true, true), 0.45));
        assert!(near(aimed(0.4, &better, false, true), 0.35));
        let worse = p(Direction::Worsen, Some(0.05));
        assert!(near(aimed(0.4, &worse, true, true), 0.35));
        assert!(near(aimed(0.98, &better, true, true), 1.0));
        assert!(near(
            aimed(0.4, &p(Direction::NoChange, None), true, true),
            0.4
        ));
        assert_eq!(aimed(0.4, &p(Direction::Improve, None), true, true), None);
        assert_eq!(direction("error_rate"), Some(false));
        assert_eq!(direction("success:search"), Some(true));
        assert_eq!(direction("clicks"), None);
    }
}
