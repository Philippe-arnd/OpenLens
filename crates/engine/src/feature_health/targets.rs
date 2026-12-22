//! A feature's quality targets in its health (#1078, D-173): the bar each
//! rule of the verdict uses, how the feature does against each of its
//! targets, and the targets its last [`DAYS`] days support.
//!
//! A target replaces only the fixed rule it matches (D-169):
//! `error_free_sessions` the [`PAINFUL_ERRORS`] rule, `lcp_p75_ms` the
//! poor-page rule and `rating` the [`PAINFUL_RATING`] rule. `completion`
//! and `inp_p75_ms` are added checks. A stopped success event, errors in
//! half of the sessions and frictions apply as before, so no target hides
//! a broken feature. A target is judged on D-169's minimum samples; below
//! them it is not checked, never met, and the rule it replaces stays
//! silent too.
//!
//! A draft holds the feature to what its last [`DAYS`] days did, less a
//! margin for its sample: the lower bound of the 95% Wilson interval for
//! a share, the slowest measured page rounded up for speed, the mean
//! rounded down to the half point for the rating. It is offered only when
//! it is stricter than the bar the feature has today: a draft never
//! lowers a bar, so it can never hide what the fixed rules see.

use openlens_featuremap::Targets;
use serde::Serialize;

use super::{
    Completion, DAYS, MIN_RATINGS, MIN_SESSIONS, Measures, PAINFUL_ERRORS, PAINFUL_RATING,
    PageHealth, Unread,
};
use crate::insights::MIN_GROUP;

/// Shares and ratings closer than this are equal.
const EPSILON: f64 = 1e-9;
/// The target holds.
pub const MET: &str = "met";
/// The target is missed: the feature is used but painful.
pub const MISSED: &str = "missed";
/// Too small a sample, or a measure that could not be read: never met.
pub const UNCHECKED: &str = "unchecked";

/// The bar each rule of the verdict uses: the feature's target where the
/// map sets one, the fixed rule otherwise.
#[derive(Debug, Clone, Copy)]
pub(super) struct Bar {
    /// The share of its sessions without an error to keep, when set.
    error_free: Option<f64>,
    /// The mean rating to keep, when set.
    rating: Option<f64>,
    /// The LCP p75 each page must stay at or under, when set.
    pub lcp_ms: Option<f64>,
}

impl Bar {
    /// The bar of a feature with targets `t`.
    pub(super) fn of(t: &Targets) -> Self {
        Self {
            error_free: t.error_free_sessions,
            rating: t.rating,
            lcp_ms: t.lcp_p75_ms,
        }
    }

    /// Whether `s`, the share of its sessions with an error, is painful.
    pub(super) fn errors_painful(&self, s: f64) -> bool {
        match self.error_free {
            Some(t) => 1.0 - s < t - EPSILON,
            None => s >= PAINFUL_ERRORS,
        }
    }

    /// Whether a mean rating of `x` is painful: under its target, else
    /// under [`PAINFUL_RATING`].
    pub(super) fn rating_painful(&self, x: f64) -> bool {
        match self.rating {
            Some(t) => x < t - EPSILON,
            None => x < PAINFUL_RATING,
        }
    }

    /// The error-free share it is held to, when the map sets one.
    pub(super) fn error_free(&self) -> Option<f64> {
        self.error_free
    }

    /// Whether page `p` is slow: above its LCP target from [`MIN_GROUP`]
    /// measurements, or poor without a target.
    pub(super) fn slow(&self, p: &PageHealth) -> bool {
        match self.lcp_ms {
            Some(t) => p.samples >= MIN_GROUP && p.p75.is_some_and(|v| v > t),
            None => p.rating == "poor",
        }
    }
}

/// How the feature does against one of its targets.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct TargetCheck {
    /// `completion`, `error_free_sessions`, `lcp_p75_ms`, `inp_p75_ms` or
    /// `rating`.
    pub measure: &'static str,
    /// What it measures, in words.
    pub label: &'static str,
    /// The target.
    pub target: f64,
    /// The value judged, none when not measured. For speed: the p75 of
    /// the first page above the target, else of the slowest page.
    pub value: Option<f64>,
    /// The sessions, measurements or ratings behind the value.
    pub sample: i64,
    /// For speed: the page judged.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub page: Option<String>,
    /// [`MET`], [`MISSED`] or [`UNCHECKED`].
    pub state: &'static str,
    /// Why it is not checked, in a few words.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub why: Option<String>,
}

/// What a measure is, in words.
#[must_use]
pub fn label(measure: &str) -> &'static str {
    match measure {
        "completion" => "Task completion",
        "error_free_sessions" => "Sessions without an error",
        "lcp_p75_ms" => "Main content shown, p75",
        "inp_p75_ms" => "Response to a click, p75",
        "rating" => "Mean rating",
        _ => "Target",
    }
}

/// A value of `measure` in words: `98%`, `99.5%`, `2.5 s`, `4.0 / 5`.
#[must_use]
pub fn show(measure: &str, v: f64) -> String {
    match measure {
        "completion" | "error_free_sessions" => {
            let x = (v * 1000.0).round() / 10.0;
            if x.fract() == 0.0 {
                format!("{x:.0}%")
            } else {
                format!("{x:.1}%")
            }
        }
        "lcp_p75_ms" => crate::vitals::show("LCP", v),
        "inp_p75_ms" => crate::vitals::show("INP", v),
        _ => format!("{v:.1} / 5"),
    }
}

/// The poor threshold of vital `name`, in ms: a page above it is poor.
fn poor(name: &str) -> f64 {
    crate::vitals_guide(name).map_or(f64::MAX, |g| g.poor)
}

/// A share target: `k` of `n` sessions, judged from [`MIN_SESSIONS`];
/// `kn` is none when they could not be read (an unread sentence says so).
fn share(measure: &'static str, target: f64, kn: Option<(i64, i64)>) -> TargetCheck {
    let (k, n) = kn.unwrap_or((0, 0));
    let value = (n > 0).then(|| k.clamp(0, n) as f64 / n as f64);
    let (state, why) = match value {
        _ if kn.is_none() => (UNCHECKED, None),
        _ if n < MIN_SESSIONS => (
            UNCHECKED,
            Some(format!(
                "{} used it in the last {DAYS} days, {MIN_SESSIONS} are needed",
                sessions(n)
            )),
        ),
        Some(v) if v < target - EPSILON => (MISSED, None),
        _ => (MET, None),
    };
    TargetCheck {
        measure,
        label: label(measure),
        target,
        value,
        sample: n,
        page: None,
        state,
        why,
    }
}

/// "only 4 sessions", "no session".
fn sessions(n: i64) -> String {
    match n {
        0 => "no session".to_owned(),
        1 => "only 1 session".to_owned(),
        n => format!("only {n} sessions"),
    }
}

/// A speed target: each page from [`MIN_GROUP`] measurements at or under
/// `target`. `pages`: path, p75 and measurements, most used first; none
/// when the speed could not be read.
fn speed(
    measure: &'static str,
    target: f64,
    pages: Option<Vec<(&str, Option<f64>, i64)>>,
) -> TargetCheck {
    let measured: Vec<(&str, f64, i64)> = pages
        .iter()
        .flatten()
        .filter(|(_, _, n)| *n >= MIN_GROUP)
        .filter_map(|(p, v, n)| Some((*p, (*v)?, *n)))
        .collect();
    let judged = measured
        .iter()
        .find(|(_, v, _)| *v > target)
        .or_else(|| measured.iter().max_by(|a, b| a.1.total_cmp(&b.1)));
    let (state, why) = match judged {
        _ if pages.is_none() => (UNCHECKED, None),
        None => (
            UNCHECKED,
            Some(format!(
                "no page of it has {MIN_GROUP} measurements in the last {DAYS} days"
            )),
        ),
        Some((_, v, _)) if *v > target => (MISSED, None),
        Some(_) => (MET, None),
    };
    TargetCheck {
        measure,
        label: label(measure),
        target,
        value: judged.map(|(_, v, _)| *v),
        sample: judged.map_or(0, |(_, _, n)| *n),
        page: judged.map(|(p, _, _)| (*p).to_owned()),
        state,
        why,
    }
}

/// How the feature does against each of its targets, in the map's order.
pub(super) fn checks(m: &Measures) -> Vec<TargetCheck> {
    let t = &m.targets;
    let lost = |x: Unread| m.unread.contains(&x);
    let mut out = Vec::new();
    if let Some(target) = t.completion {
        let kn = m
            .completion
            .as_ref()
            .map(|c: &Completion| (c.completed, c.sessions));
        out.push(share("completion", target, kn));
    }
    if let Some(target) = t.error_free_sessions {
        let e = &m.errors;
        let kn = (!lost(Unread::Errors))
            .then(|| (e.sessions - e.with_errors.min(e.sessions), e.sessions));
        out.push(share("error_free_sessions", target, kn));
    }
    let pages = |f: fn(&PageHealth) -> (Option<f64>, i64)| {
        (!lost(Unread::Speed)).then(|| {
            m.pages
                .iter()
                .map(|p| {
                    let (v, n) = f(p);
                    (p.path.as_str(), v, n)
                })
                .collect::<Vec<_>>()
        })
    };
    if let Some(target) = t.lcp_p75_ms {
        out.push(speed("lcp_p75_ms", target, pages(|p| (p.p75, p.samples))));
    }
    if let Some(target) = t.inp_p75_ms {
        out.push(speed(
            "inp_p75_ms",
            target,
            pages(|p| (p.inp_p75, p.inp_samples)),
        ));
    }
    if let Some(target) = t.rating {
        let (state, why) = match &m.said {
            None => (
                UNCHECKED,
                Some("the feedback could not be read right now".to_owned()),
            ),
            Some(s) if s.rated < MIN_RATINGS || s.mean.is_none() => (
                UNCHECKED,
                Some(format!(
                    "{} in the last {DAYS} days, {MIN_RATINGS} are needed",
                    match s.rated {
                        0 => "no rating".to_owned(),
                        1 => "only 1 rating".to_owned(),
                        n => format!("only {n} ratings"),
                    }
                )),
            ),
            Some(s) if s.mean.is_some_and(|x| x < target - EPSILON) => (MISSED, None),
            Some(_) => (MET, None),
        };
        out.push(TargetCheck {
            measure: "rating",
            label: label("rating"),
            target,
            value: m.said.as_ref().and_then(|s| s.mean),
            sample: m.said.as_ref().map_or(0, |s| s.rated),
            page: None,
            state,
            why,
        });
    }
    out
}

/// A missed added check (completion or INP) as a reason and its few
/// words for the summary; none for the others, whose rule says it.
pub(super) fn missed(c: &TargetCheck) -> Option<(String, String)> {
    if c.state != MISSED {
        return None;
    }
    let v = c.value?;
    let (value, target) = (show(c.measure, v), show(c.measure, c.target));
    match c.measure {
        "completion" => Some((
            format!(
                "{value} of the sessions that used it completed its task, under its target of {target} ({} of {}, last {DAYS} days).",
                (v * c.sample as f64).round(),
                c.sample
            ),
            format!("only {value} of its sessions complete its task"),
        )),
        "inp_p75_ms" => {
            let page = c.page.as_deref().unwrap_or("its pages");
            Some((
                format!(
                    "On {page}, one click in four waits {value} or more for the page to respond, above its target of {target} (last {DAYS} days)."
                ),
                format!("{page} responds slowly"),
            ))
        }
        _ => None,
    }
}

/// The targets its last [`DAYS`] days support, each stricter than the bar
/// the feature has today (its target, else the fixed rule).
pub(super) fn draft(m: &Measures) -> Targets {
    let t = &m.targets;
    let lost = |x: Unread| m.unread.contains(&x);
    let floor_share = |lo: f64| (lo * 100.0 + EPSILON).floor() / 100.0;
    let low = |k: i64, n: i64| {
        (n >= MIN_SESSIONS)
            .then(|| crate::stats::wilson(k, n))
            .flatten()
            .map(|(lo, _)| floor_share(lo))
    };
    let completion = m
        .completion
        .as_ref()
        .and_then(|c| low(c.completed, c.sessions))
        .filter(|d| *d > t.completion.unwrap_or(0.0) + EPSILON);
    let e = &m.errors;
    let error_free = (!lost(Unread::Errors))
        .then(|| low(e.sessions - e.with_errors.min(e.sessions), e.sessions))
        .flatten()
        .filter(|d| *d > t.error_free_sessions.unwrap_or(1.0 - PAINFUL_ERRORS) + EPSILON);
    let slowest = |f: fn(&PageHealth) -> (Option<f64>, i64), step: f64| {
        (!lost(Unread::Speed))
            .then(|| {
                m.pages
                    .iter()
                    .map(f)
                    .filter(|(_, n)| *n >= MIN_GROUP)
                    .filter_map(|(v, _)| v)
                    .reduce(f64::max)
            })
            .flatten()
            .map(|v| (v / step).ceil() * step)
            .filter(|d| *d >= 1.0)
    };
    let lcp = slowest(|p| (p.p75, p.samples), 100.0)
        .filter(|d| *d < t.lcp_p75_ms.unwrap_or_else(|| poor("LCP")) - EPSILON);
    let inp = slowest(|p| (p.inp_p75, p.inp_samples), 50.0)
        .filter(|d| *d < t.inp_p75_ms.unwrap_or_else(|| poor("INP")) - EPSILON);
    let rating = m
        .said
        .as_ref()
        .filter(|s| s.rated >= MIN_RATINGS)
        .and_then(|s| s.mean)
        .map(|x| (x * 2.0 + EPSILON).floor() / 2.0)
        .filter(|d| *d > t.rating.unwrap_or(PAINFUL_RATING) + EPSILON && *d <= 5.0);
    Targets {
        completion,
        error_free_sessions: error_free,
        lcp_p75_ms: lcp,
        inp_p75_ms: inp,
        rating,
    }
}
