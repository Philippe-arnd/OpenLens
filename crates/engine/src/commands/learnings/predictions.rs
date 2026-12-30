//! Predictions (#1092, D-235): what an agent or a person expects of a
//! change before it ships, compared with the conclusion someone recorded
//! after. A prediction is made once, never replaced, and refused once the
//! change shipped or was concluded: else it would predict nothing. The day
//! a change was closed can be told later than it happened: a prediction
//! made after that day is kept and shown, and never scored.
//!
//! How well a group predicts is its Brier score: the mean of
//! (confidence − happened)², 0 when always right and sure, 0.25 when
//! always 50% sure, 1 when always wrong and sure.

use openlens_meta::Meta;
use openlens_meta::product_memory::PredictionRow;
use serde::{Deserialize, Serialize};

use super::{Conclusion, store};
use crate::commands::Error;
use crate::commands::tickets::{self, Ticket};
use crate::findings::{self, Kind, NOT_ENOUGH};

/// What a change is expected to do to its metric.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Direction {
    /// It gets better.
    Improve,
    /// It gets worse, and the change is worth it.
    Worsen,
    /// It stays as it is.
    NoChange,
}

impl Direction {
    const ALL: [Self; 3] = [Self::Improve, Self::Worsen, Self::NoChange];

    /// Its name.
    #[must_use]
    pub const fn word(self) -> &'static str {
        match self {
            Self::Improve => "improve",
            Self::Worsen => "worsen",
            Self::NoChange => "no_change",
        }
    }

    /// The direction of a name; none for an unknown one.
    #[must_use]
    pub fn parse(s: &str) -> Option<Self> {
        Self::ALL.into_iter().find(|d| d.word() == s)
    }

    /// What is expected, in words.
    #[must_use]
    pub const fn expected(self) -> &'static str {
        match self {
            Self::Improve => "it improves",
            Self::Worsen => "it gets worse",
            Self::NoChange => "nothing changes",
        }
    }

    /// The conclusion of a ticket finding that says it happened.
    const fn happened(self) -> &'static str {
        match self {
            Self::Improve => "improved",
            Self::Worsen => "worse",
            Self::NoChange => "no_change",
        }
    }
}

/// Who predicts. Two groups, and no name: a small app has too few
/// predictions to score one person or one agent.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Author {
    /// A coding agent, with its token.
    Agent,
    /// A person, on the dashboard.
    Person,
}

impl Author {
    /// Its name.
    #[must_use]
    pub const fn word(self) -> &'static str {
        match self {
            Self::Agent => "agent",
            Self::Person => "person",
        }
    }

    /// The group, as a page names it.
    #[must_use]
    pub const fn group(self) -> &'static str {
        match self {
            Self::Agent => "Agents",
            Self::Person => "People",
        }
    }

    fn parse(s: &str) -> Option<Self> {
        [Self::Agent, Self::Person]
            .into_iter()
            .find(|a| a.word() == s)
    }
}

/// A prediction as its author gives it.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Prediction {
    /// What is expected.
    pub direction: Direction,
    /// By how much, in the metric's own unit (0.05 for 5 points of a
    /// share). Shown, never scored.
    #[serde(default)]
    pub size: Option<f64>,
    /// How sure, 0 to 1.
    pub confidence: f64,
}

impl Prediction {
    /// Check it before anything is stored.
    ///
    /// # Errors
    /// [`Error::Invalid`] says what is wrong.
    pub fn check(&self) -> Result<(), Error> {
        if !self.confidence.is_finite() || !(0.0..=1.0).contains(&self.confidence) {
            return Err(Error::Invalid(
                "prediction.confidence: a number from 0 to 1".into(),
            ));
        }
        if self
            .size
            .is_some_and(|s| !s.is_finite() || !(0.0..=1e12).contains(&s))
        {
            return Err(Error::Invalid(
                "prediction.size: a positive number, in the metric's own unit".into(),
            ));
        }
        Ok(())
    }
}

/// A prediction next to what happened.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct PredictionView {
    /// Who made it.
    pub author: Author,
    /// Day (YYYY-MM-DD, UTC).
    pub day: String,
    /// The prediction.
    #[serde(flatten)]
    pub prediction: Prediction,
    /// Whether the recorded conclusion says it happened; none while there
    /// is no conclusion, or not enough evidence for one, or when it is
    /// `late`.
    pub happened: Option<bool>,
    /// It was made after the day the change was closed: its result could
    /// be read already, so it is not scored.
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    pub late: bool,
}

impl PredictionView {
    /// In one line: `An agent predicted, 70% sure: it improves, by 0.05
    /// (right)`.
    #[must_use]
    pub fn line(&self) -> String {
        let p = &self.prediction;
        let size = p.size.map_or_else(String::new, |s| format!(", by {s}"));
        let happened = match self.happened {
            Some(true) => " (right)",
            Some(false) => " (wrong)",
            None if self.late => " (made after the change, not scored)",
            None => "",
        };
        format!(
            "{} predicted, {:.0}% sure: {}{size}{happened}",
            match self.author {
                Author::Agent => "An agent",
                Author::Person => "A person",
            },
            p.confidence * 100.0,
            p.direction.expected()
        )
    }
}

/// How well a group predicts.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct Calibration {
    /// The group.
    pub author: Author,
    /// Its predictions with a conclusion: how much its score rests on.
    pub judged: usize,
    /// Of those, the ones whose conclusion is what was predicted.
    pub right: usize,
    /// Its Brier score, 0 (best) to 1; none without a judged prediction.
    pub brier: Option<f64>,
}

/// One stored prediction and what became of it.
struct Seen {
    fp: String,
    author: Author,
    attempt: i64,
    at: i64,
    prediction: Prediction,
    /// The conclusion recorded after it, before this author's next
    /// prediction on the same finding.
    conclusion: Option<Conclusion>,
    /// Made after the change that conclusion is about was closed.
    late: bool,
}

impl Seen {
    fn happened(&self) -> Option<bool> {
        let c = self.conclusion.as_ref().filter(|_| !self.late)?;
        (c.conclusion != NOT_ENOUGH).then_some(c.conclusion == self.prediction.direction.happened())
    }
}

/// The predictions of a project, each with the conclusion that judges it.
pub(crate) struct Judged {
    seen: Vec<Seen>,
}

/// The conclusions recorded on tickets, oldest first, with when each was
/// last written (Unix seconds): their findings, the same that conclude the
/// tickets (#1146, D-211). What OpenLens judged before 0.19 is not one: it
/// has no author and no date, so it judges no prediction.
fn conclusions(meta: &Meta, project: &str) -> Result<Vec<(String, i64, Conclusion)>, Error> {
    let mut out: Vec<(String, i64, Conclusion)> = findings::load(meta, project, true, usize::MAX)
        .map_err(Error::Storage)?
        .into_iter()
        .filter(|f| f.kind == Kind::Ticket)
        .map(|f| {
            let at =
                chrono::DateTime::parse_from_rfc3339(&f.latest.at).map_or(0, |t| t.timestamp());
            (
                f.subject,
                at,
                Conclusion {
                    finding: f.id,
                    conclusion: f.latest.said.conclusion,
                    reason: f.latest.said.reason,
                    by: f.latest.author,
                    at: f.latest.at,
                },
            )
        })
        .collect();
    out.sort_by_key(|(_, at, c)| (*at, c.finding));
    Ok(out)
}

/// The day the change `c` concludes was closed, else the day of the
/// release that shipped it; none when neither is known. A ticket names its
/// last finding only: an earlier one is about the last ticket of `fp`.
fn over(all: &[Ticket], fp: &str, c: &Conclusion) -> Option<String> {
    let concluded = |t: &&Ticket| {
        let on = t.concluded.as_ref().and_then(|x| x.finding);
        on.is_some_and(|(id, _)| id == c.finding)
    };
    let t = all
        .iter()
        .rfind(concluded)
        .or_else(|| all.iter().rfind(|t| t.fp == fp))?;
    let shipped = || t.shipped_in.as_deref()?.rsplit_once('|').map(|(_, d)| d);
    t.closed
        .as_deref()
        .or_else(shipped)
        .filter(|d| !d.is_empty())
        .map(str::to_owned)
}

impl Judged {
    pub(crate) fn load(meta: &Meta, project: &str) -> Result<Self, Error> {
        let rows = meta.predictions(project).map_err(store)?;
        let conclusions = conclusions(meta, project)?;
        let tickets = if rows.is_empty() {
            Vec::new()
        } else {
            tickets::read(meta, project)?
        };
        let seen = rows
            .iter()
            .filter_map(|r| {
                let until = rows
                    .iter()
                    .filter(|x| x.fp == r.fp && x.author == r.author && x.attempt > r.attempt)
                    .map(|x| x.at)
                    .min();
                let conclusion = conclusions
                    .iter()
                    .rfind(|(fp, at, _)| {
                        *fp == r.fp && *at >= r.at && until.is_none_or(|u| *at < u)
                    })
                    .map(|(_, _, c)| c.clone());
                // Within the same day, nothing says which came first.
                let late = conclusion
                    .as_ref()
                    .and_then(|c| over(&tickets, &r.fp, c))
                    .is_some_and(|day| super::day(r.at) > day);
                Some(Seen {
                    fp: r.fp.clone(),
                    author: Author::parse(&r.author)?,
                    attempt: r.attempt,
                    at: r.at,
                    prediction: Prediction {
                        direction: Direction::parse(&r.direction)?,
                        size: r.size,
                        confidence: r.confidence,
                    },
                    conclusion,
                    late,
                })
            })
            .collect();
        Ok(Self { seen })
    }

    /// The predictions of an attempt: those its conclusion judges; for the
    /// `last` attempt without one, those nothing judged yet.
    pub(crate) fn predictions(
        &self,
        fp: &str,
        conclusion: Option<&Conclusion>,
        last: bool,
    ) -> Vec<PredictionView> {
        self.seen
            .iter()
            .filter(|s| {
                s.fp == fp
                    && match (&s.conclusion, conclusion) {
                        (Some(a), Some(b)) => a.finding == b.finding,
                        (None, None) => last,
                        _ => false,
                    }
            })
            .map(view)
            .collect()
    }

    /// The predictions on `fp` that nothing judged yet.
    pub(crate) fn waiting(&self, fp: &str) -> Vec<PredictionView> {
        self.predictions(fp, None, true)
    }

    /// Each group's calibration.
    pub(crate) fn calibration(&self) -> Vec<Calibration> {
        [Author::Agent, Author::Person]
            .into_iter()
            .map(|author| {
                let of: Vec<(f64, bool)> = self
                    .seen
                    .iter()
                    .filter(|s| s.author == author)
                    .filter_map(|s| Some((s.prediction.confidence, s.happened()?)))
                    .collect();
                Calibration {
                    author,
                    judged: of.len(),
                    right: of.iter().filter(|(_, happened)| *happened).count(),
                    brier: (!of.is_empty()).then(|| brier(&of)),
                }
            })
            .collect()
    }
}

/// The mean of (confidence − happened)².
pub(super) fn brier(of: &[(f64, bool)]) -> f64 {
    let sum: f64 = of
        .iter()
        .map(|(c, h)| (c - f64::from(u8::from(*h))).powi(2))
        .sum();
    sum / of.len().max(1) as f64
}

fn view(s: &Seen) -> PredictionView {
    PredictionView {
        author: s.author,
        day: super::day(s.at),
        prediction: s.prediction,
        happened: s.happened(),
        late: s.late,
    }
}

/// The refusal of a second prediction.
fn again() -> Error {
    Error::Invalid(
        "prediction: one was already made on this change, and it is never replaced".into(),
    )
}

/// The prediction `p` of `author` on the action `fp`, checked and ready to
/// [`keep`]; none without one, or when the same was already made.
///
/// # Errors
/// [`Error::Invalid`] when it is out of bounds, when this author already
/// predicted something else, or when the change shipped, closed or was
/// concluded: it would predict nothing.
pub(crate) fn ready(
    meta: &Meta,
    project: &str,
    fp: &str,
    author: Author,
    p: Option<&Prediction>,
) -> Result<Option<PredictionRow>, Error> {
    let Some(p) = p else {
        return Ok(None);
    };
    p.check()?;
    let judged = Judged::load(meta, project)?;
    let mine: Vec<&Seen> = judged
        .seen
        .iter()
        .filter(|s| s.fp == fp && s.author == author)
        .collect();
    if let Some(s) = mine.iter().find(|s| s.conclusion.is_none()) {
        return if s.prediction == *p {
            Ok(None)
        } else {
            Err(again())
        };
    }
    let open = findings::open(meta, project)
        .map_err(Error::Storage)?
        .iter()
        .any(|f| f.kind == Kind::Ticket && f.subject == fp);
    if open {
        return Err(Error::Invalid(
            "prediction: a finding already concludes this ticket. Close it before you predict a new attempt.".into(),
        ));
    }
    let last = tickets::read(meta, project)?
        .into_iter()
        .rev()
        .find(|t| t.fp == fp);
    // One closed without being done (D-278) is still to come.
    let done = |t: Ticket| {
        t.outcome.is_none() && t.dropped.is_none() && (t.closed.is_some() || t.shipped_in.is_some())
    };
    if last.is_some_and(done) {
        return Err(Error::Invalid(
            "prediction: this change is already closed or shipped. Predict before it ships.".into(),
        ));
    }
    Ok(Some(PredictionRow {
        fp: fp.to_owned(),
        author: author.word().to_owned(),
        // Past the last one, not their count: the oldest may be pruned.
        attempt: mine.iter().map(|s| s.attempt + 1).max().unwrap_or(0),
        at: chrono::Utc::now().timestamp(),
        direction: p.direction.word().to_owned(),
        size: p.size,
        confidence: p.confidence,
    }))
}

/// Keep what [`ready`] gave.
///
/// # Errors
/// [`Error::Invalid`] when this author predicted in the meantime.
pub(crate) fn keep(meta: &Meta, project: &str, row: Option<&PredictionRow>) -> Result<(), Error> {
    match row {
        None => Ok(()),
        Some(r) if meta.add_prediction(project, r).map_err(store)? => Ok(()),
        Some(_) => Err(again()),
    }
}

/// Remove what a person predicted on the action `fp` since their approval at
/// `at`, which was undone (D-382).
///
/// # Errors
/// [`Error::Storage`] when it cannot be removed.
pub(crate) fn take_back(meta: &Meta, project: &str, fp: &str, at: i64) -> Result<(), Error> {
    meta.remove_predictions(project, fp, Author::Person.word(), at)
        .map_err(store)
}
