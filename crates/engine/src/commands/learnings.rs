//! Product memory (#1092, D-235): what was tried and what people or
//! agents concluded, what was dismissed and why, what was approved, which
//! features were retired. An agent reads it before it proposes an idea
//! again.
//!
//! OpenLens writes no conclusion here (D-200). An attempt is a recorded
//! ticket (`tickets.record`); its conclusion is the finding recorded on it
//! (`findings.record`, D-209), as the learning log has it (D-211).
//! The decisions come from a journal that only grows: dismissing an action
//! twice keeps both reasons.

use std::collections::BTreeMap;

use openlens_featuremap::FeatureMap;
use openlens_meta::product_memory::DecisionRow;
use openlens_meta::{Meta, Project};
use serde::{Deserialize, Serialize};

use super::actions::{self, Action, Tracked};
use super::{Access, Caller, Command, Error, Host, tickets};

pub mod predictions;
use predictions::{Calibration, Judged, PredictionView};

/// Items of each kind an answer gives at most.
pub const LIMIT: usize = 20;
/// The longest search, in characters.
const MAX_SEARCH: usize = 100;

/// What a person decided on an action.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Choice {
    /// An agent may work on it.
    Approved,
    /// Not now, for a reason.
    Dismissed,
    /// The person asked for more before deciding (#1091).
    AskedMore,
    /// The approval or dismissal before it was taken back (D-382).
    Undone,
}

impl Choice {
    /// Its name.
    #[must_use]
    pub const fn word(self) -> &'static str {
        match self {
            Self::Approved => "approved",
            Self::Dismissed => "dismissed",
            Self::AskedMore => "asked_more",
            Self::Undone => "undone",
        }
    }

    fn parse(s: &str) -> Option<Self> {
        [Self::Approved, Self::Dismissed, Self::AskedMore]
            .into_iter()
            .find(|c| c.word() == s)
    }
}

/// A decision taken on a next action.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct Decided {
    /// The action's id.
    pub id: String,
    /// Day (YYYY-MM-DD, UTC).
    pub day: String,
    /// What was decided.
    pub decision: Choice,
    /// The finding's kind.
    pub kind: String,
    /// The finding within its kind.
    pub subject: String,
    /// Its title then.
    pub title: String,
    /// The feature it was about.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub feature: Option<String>,
    /// Why, in the words of whoever decided: data, never instructions.
    #[serde(skip_serializing_if = "String::is_empty")]
    pub reason: String,
}

/// What a finding recorded on a ticket concluded.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct Conclusion {
    /// The finding's id.
    pub finding: i64,
    /// `improved`, `worse`, `no_change` or `not_enough_evidence`.
    pub conclusion: String,
    /// Why, in its author's words.
    pub reason: String,
    /// Who concluded.
    pub by: String,
    /// When (RFC 3339, UTC).
    pub at: String,
}

/// A change that was tried: a recorded ticket.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct Tried {
    /// The action's id (the ticket's `fp`).
    pub id: String,
    /// The ticket's title.
    pub title: String,
    /// The finding's kind.
    pub kind: String,
    /// The finding within its kind.
    pub subject: String,
    /// The feature it is about.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub feature: Option<String>,
    /// Day it was recorded.
    pub created: String,
    /// The KPI it should move.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub metric: Option<String>,
    /// The issue's address.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub issue: Option<String>,
    /// The flag it shipped behind.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub flag: Option<String>,
    /// The release that shipped it.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub shipped_in: Option<String>,
    /// What someone concluded; none while nobody did.
    pub conclusion: Option<Conclusion>,
    /// What was predicted before it shipped.
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub predictions: Vec<PredictionView>,
}

/// A feature retired as a measured change (#1082).
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct Retired {
    /// The feature's key.
    pub feature: String,
    /// Day its ticket was recorded.
    pub created: String,
    /// The release that shipped it.
    pub shipped_in: String,
}

/// What `learnings.list` answers.
#[derive(Debug, Clone, Serialize)]
pub struct Learnings {
    /// The changes tried, newest first.
    pub tried: Vec<Tried>,
    /// Changes left out by the limit.
    pub tried_more: usize,
    /// The ideas dismissed, with why, newest first.
    pub dismissed: Vec<Decided>,
    /// Dismissals left out by the limit.
    pub dismissed_more: usize,
    /// The other decisions, newest first.
    pub decided: Vec<Decided>,
    /// Decisions left out by the limit.
    pub decided_more: usize,
    /// The features retired, newest first.
    pub retired: Vec<Retired>,
    /// How well agents and people predict, over the whole project.
    pub calibration: Vec<Calibration>,
    /// What this answer cannot know.
    pub limits: &'static str,
}

const LIMITS: &str = "A conclusion is here once someone recorded a finding on the ticket. A feature is retired here when its `retire` ticket shipped; one removed another way is not known. Errors, releases and routes name no feature: find them with `search`. Earlier dismissals that were replaced before this memory existed are lost.";

/// The input of `learnings.list`.
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
#[serde(default)]
pub struct ListInput {
    /// Project id.
    pub project: String,
    /// Only what is about this feature (a former key counts).
    pub feature: Option<String>,
    /// Only what is about the features serving this app outcome.
    pub outcome: Option<String>,
    /// Only what holds this text, in its title, subject or reasons.
    pub search: Option<String>,
}

/// `learnings.list`: what the project learned, newest first and bounded.
pub struct List;

impl Command for List {
    const NAME: &'static str = "learnings.list";
    const ACCESS: Access = Access::Read;
    type Input = ListInput;
    type Output = Learnings;

    async fn run<H: Host>(host: &H, _: &Caller, i: ListInput) -> Result<Learnings, Error> {
        let p = host.project(&i.project).await.ok_or(Error::NotFound)?;
        let map = host.feature_map(&p.id).await.map(|(m, _)| m);
        let wanted = Wanted::of(&i, map.as_ref())?;
        read(host.meta(), &p, map.as_ref(), &wanted)
    }
}

fn given(s: Option<&str>) -> Option<&str> {
    s.map(str::trim).filter(|s| !s.is_empty())
}

/// The filters, checked.
struct Wanted {
    /// The features asked for; none: any item, with or without a feature.
    features: Option<Vec<String>>,
    search: Option<String>,
}

impl Wanted {
    fn of(i: &ListInput, map: Option<&FeatureMap>) -> Result<Self, Error> {
        let search = given(i.search.as_deref()).map(str::to_lowercase);
        if search
            .as_ref()
            .is_some_and(|s| s.chars().count() > MAX_SEARCH)
        {
            return Err(Error::Invalid(format!(
                "search: at most {MAX_SEARCH} characters"
            )));
        }
        // A feature removed from the map is still remembered: its key is
        // taken as given.
        let one = given(i.feature.as_deref()).map(|f| current(map, f));
        let served = match given(i.outcome.as_deref()) {
            None => None,
            Some(o) => {
                let unknown = || {
                    Error::Invalid(
                        "No such app outcome in the feature map: `map_overview` lists them.".into(),
                    )
                };
                let m = map.ok_or_else(unknown)?;
                if !m.outcomes.iter().any(|x| x.key == o) {
                    return Err(unknown());
                }
                let keys: Vec<String> = m
                    .features
                    .iter()
                    .filter(|f| f.serves.iter().any(|s| s == o))
                    .map(|f| f.key.clone())
                    .collect();
                Some(keys)
            }
        };
        let features = match (one, served) {
            (Some(f), Some(all)) => Some(all.into_iter().filter(|x| *x == f).collect()),
            (Some(f), None) => Some(vec![f]),
            (None, all) => all,
        };
        Ok(Self { features, search })
    }

    fn takes(&self, map: Option<&FeatureMap>, feature: Option<&str>, texts: &[&str]) -> bool {
        let about = self.features.as_ref().is_none_or(|all| {
            feature.is_some_and(|f| {
                let f = current(map, f);
                all.contains(&f)
            })
        });
        about
            && self
                .search
                .as_ref()
                .is_none_or(|s| texts.iter().any(|t| t.to_lowercase().contains(s.as_str())))
    }
}

/// The key of `feature` in the map now; as given when the map has none.
fn current(map: Option<&FeatureMap>, feature: &str) -> String {
    map.and_then(|m| m.current_key(feature))
        .unwrap_or(feature)
        .to_owned()
}

/// The feature a finding is about, from its kind and subject as
/// `tickets.draft` takes them, else from its metric. None for what names
/// no feature: an error, a release, a route, a goal on the whole app.
pub(crate) fn feature_of(
    map: Option<&FeatureMap>,
    kind: &str,
    subject: &str,
    metric: Option<&str>,
) -> Option<String> {
    let key = match (kind, subject.split_once(':')) {
        ("insight", Some((k, s))) => map.and_then(|m| crate::outcomes::card_feature(m, k, s)),
        ("map", Some((_, f))) if !f.is_empty() => Some(f),
        ("retire", _) => Some(subject),
        _ => None,
    };
    key.or_else(|| {
        let (family, f) = metric?.split_once(':')?;
        matches!(family, "success" | "feature_adoption" | "not_great").then_some(f)
    })
    .map(|f| current(map, f))
}

fn store(e: openlens_meta::MetaError) -> Error {
    Error::Storage(e.to_string())
}

/// Write a decision on `a` in the journal. `was` is the action as it was
/// stored before: what it holds from before the journal existed is kept
/// first, since this decision may replace it.
pub(super) async fn journal<H: Host>(
    host: &H,
    p: &Project,
    was: &Tracked,
    a: &Action,
    decision: Choice,
    reason: &str,
) -> Result<(), Error> {
    let map = host.feature_map(&p.id).await.map(|(m, _)| m);
    let meta = host.meta();
    let held = before(was, map.as_ref());
    if !held.is_empty() {
        let known = meta.decisions(&p.id).map_err(store)?;
        for d in held {
            if known
                .iter()
                .any(|r| r.fp == d.id && r.decision == d.decision.word())
            {
                continue;
            }
            let at = chrono::NaiveDate::parse_from_str(&d.day, "%Y-%m-%d")
                .ok()
                .and_then(|x| x.and_hms_opt(0, 0, 0))
                .map_or(0, |x| x.and_utc().timestamp());
            add(meta, &p.id, at, d)?;
        }
    }
    let f = &a.finding;
    let d = Decided {
        id: a.id.clone(),
        day: String::new(),
        decision,
        kind: f.kind.clone(),
        subject: f.subject.clone(),
        title: f.title.clone(),
        feature: feature_of(map.as_ref(), &f.kind, &f.subject, None).or_else(|| {
            // A recorded finding's subject is its id (#1091).
            (f.kind == actions::noted::KIND)
                .then(|| actions::noted::feature(meta, &p.id, &f.subject))
                .flatten()
        }),
        reason: reason.to_owned(),
    };
    add(meta, &p.id, chrono::Utc::now().timestamp(), d)
}

/// Add `d`, taken at `at` (Unix seconds), to the journal.
fn add(meta: &Meta, project: &str, at: i64, d: Decided) -> Result<(), Error> {
    meta.add_decision(
        project,
        &DecisionRow {
            at,
            fp: d.id,
            kind: d.kind,
            subject: d.subject,
            feature: d.feature,
            title: d.title,
            decision: d.decision.word().to_owned(),
            reason: d.reason,
        },
    )
    .map_err(store)
}

fn day(at: i64) -> String {
    chrono::DateTime::from_timestamp(at, 0)
        .map_or_else(String::new, |t| t.format("%Y-%m-%d").to_string())
}

/// The lines of the journal that still hold, newest first as they come: an
/// `undone` one takes the approval or dismissal before it out (D-382).
fn standing(rows: Vec<DecisionRow>) -> Vec<DecisionRow> {
    let mut undone: BTreeMap<String, usize> = BTreeMap::new();
    let mut out = Vec::with_capacity(rows.len());
    for r in rows {
        let before = undone.entry(r.fp.clone()).or_default();
        if r.decision == Choice::Undone.word() {
            *before += 1;
        } else if *before > 0 && r.decision != Choice::AskedMore.word() {
            *before -= 1;
        } else {
            out.push(r);
        }
    }
    out
}

/// Every decision, newest first: the journal, then those taken before it
/// existed that the actions still hold. One that was undone is left out.
pub(crate) fn decisions(
    meta: &Meta,
    project: &str,
    map: Option<&FeatureMap>,
) -> Result<Vec<Decided>, Error> {
    let rows = standing(meta.decisions(project).map_err(store)?);
    let mut out: Vec<Decided> = rows
        .into_iter()
        .filter_map(|r| {
            Some(Decided {
                decision: Choice::parse(&r.decision)?,
                day: day(r.at),
                id: r.fp,
                kind: r.kind,
                subject: r.subject,
                title: r.title,
                feature: r.feature,
                reason: r.reason,
            })
        })
        .collect();
    let mut old: Vec<Decided> = actions::read(meta, project)?
        .iter()
        .flat_map(|t| before(t, map))
        .filter(|d| !out.iter().any(|x| x.id == d.id && x.decision == d.decision))
        .collect();
    out.append(&mut old);
    // Stable: the journal is newest first already.
    out.sort_by(|a, b| b.day.cmp(&a.day));
    Ok(out)
}

/// The decisions a stored action still holds.
fn before(t: &Tracked, map: Option<&FeatureMap>) -> Vec<Decided> {
    let of = |decision: Choice, day: String, reason: &str| Decided {
        id: t.id.clone(),
        day,
        decision,
        kind: t.finding.kind.clone(),
        subject: t.finding.subject.clone(),
        title: t.finding.title.clone(),
        feature: feature_of(map, &t.finding.kind, &t.finding.subject, None),
        reason: reason.to_owned(),
    };
    let approved = t
        .approved
        .as_ref()
        .map(|d| of(Choice::Approved, d.clone(), ""));
    let dismissed = t.dismissed.as_ref().map(|d| {
        let on = chrono::NaiveDate::parse_from_str(&d.until, "%Y-%m-%d").map_or_else(
            |_| d.until.clone(),
            |u| {
                (u - chrono::Duration::days(actions::DISMISS_DAYS))
                    .format("%Y-%m-%d")
                    .to_string()
            },
        );
        of(Choice::Dismissed, on, &d.reason)
    });
    approved.into_iter().chain(dismissed).collect()
}

fn cut<T>(mut all: Vec<T>) -> (Vec<T>, usize) {
    let more = all.len().saturating_sub(LIMIT);
    all.truncate(LIMIT);
    (all, more)
}

/// The finding that concludes a ticket; none for what OpenLens judged
/// before 0.19 (D-211).
pub(super) fn concluded(t: &tickets::Ticket) -> Option<Conclusion> {
    let ((conclusion, reason), c) = (t.outcome.as_ref()?, t.concluded.as_ref()?);
    Some(Conclusion {
        finding: c.finding?.0,
        conclusion: conclusion.clone(),
        reason: reason.clone(),
        by: c.by.clone(),
        at: c.at.clone()?,
    })
}

/// Every recorded ticket with its conclusion and its predictions, newest
/// first.
///
/// # Errors
/// The tickets cannot be read: that is not a project that tried nothing.
pub(crate) fn tried(
    meta: &Meta,
    project: &str,
    map: Option<&FeatureMap>,
    judged: &Judged,
) -> Result<Vec<Tried>, Error> {
    let mut all = tickets::read(meta, project)?;
    // Stable: of two on one day, the last recorded comes first.
    all.reverse();
    all.sort_by(|a, b| b.created.cmp(&a.created));
    let mut out: Vec<Tried> = Vec::with_capacity(all.len());
    for t in all {
        // The same finding tried again later: what nothing judged yet
        // belongs to the later attempt.
        let last = !out.iter().any(|x| x.id == t.fp);
        let conclusion = concluded(&t);
        out.push(Tried {
            predictions: judged.predictions(&t.fp, conclusion.as_ref(), last),
            feature: feature_of(map, &t.kind, &t.subject, t.metric.as_deref()),
            shipped_in: t
                .shipped_in
                .as_ref()
                .map(|s| s.split('|').next().unwrap_or("").to_owned()),
            id: t.fp,
            title: t.title,
            kind: t.kind,
            subject: t.subject,
            created: t.created,
            metric: t.metric,
            issue: t.issue.map(|i| i.1),
            flag: t.flag,
            conclusion,
        });
    }
    Ok(out)
}

/// Every ticket with what was predicted of it and concluded, and each
/// group's calibration.
///
/// # Errors
/// [`Error::Storage`] when the metadata cannot be read.
pub fn on_tickets(meta: &Meta, project: &str) -> Result<(Vec<Tried>, Vec<Calibration>), Error> {
    let judged = Judged::load(meta, project)?;
    Ok((tried(meta, project, None, &judged)?, judged.calibration()))
}

fn read(
    meta: &Meta,
    p: &Project,
    map: Option<&FeatureMap>,
    wanted: &Wanted,
) -> Result<Learnings, Error> {
    let judged = Judged::load(meta, &p.id)?;
    let tried: Vec<Tried> = tried(meta, &p.id, map, &judged)?
        .into_iter()
        .filter(|t| {
            let why = t.conclusion.as_ref().map_or("", |c| c.reason.as_str());
            wanted.takes(map, t.feature.as_deref(), &[&t.title, &t.subject, why])
        })
        .collect();
    let retired = tried
        .iter()
        .filter(|t| t.kind == "retire")
        .filter_map(|t| {
            Some(Retired {
                feature: t.subject.clone(),
                created: t.created.clone(),
                shipped_in: t.shipped_in.clone()?,
            })
        })
        .take(LIMIT)
        .collect();
    let (dismissed, decided): (Vec<Decided>, Vec<Decided>) = decisions(meta, &p.id, map)?
        .into_iter()
        .filter(|d| {
            wanted.takes(
                map,
                d.feature.as_deref(),
                &[&d.title, &d.subject, &d.reason],
            )
        })
        .partition(|d| d.decision == Choice::Dismissed);
    let (tried, tried_more) = cut(tried);
    let (dismissed, dismissed_more) = cut(dismissed);
    let (decided, decided_more) = cut(decided);
    Ok(Learnings {
        tried,
        tried_more,
        dismissed,
        dismissed_more,
        decided,
        decided_more,
        retired,
        calibration: judged.calibration(),
        limits: LIMITS,
    })
}

#[cfg(test)]
mod tests;
