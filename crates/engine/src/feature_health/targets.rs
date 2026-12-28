//! A feature's quality targets in its health (#1078, D-173, D-215): how the
//! feature does against each of them, and the targets its last [`DAYS`]
//! days support.
//!
//! The owner set the bar, so missing it is a fact (D-200): a target is met
//! or missed as soon as there is something to compare, with its value, its
//! sample and, for a share, its 95% interval. It is not checked only when
//! nothing was measured or the measure could not be read. No target means
//! no bar: OpenLens has none of its own.
//!
//! A draft holds the feature to what its last [`DAYS`] days did, less a
//! margin for its sample: the lower bound of the 95% Wilson interval for
//! a share, the slowest measured page rounded up for speed, the mean
//! rounded down to the half point for the rating. It is offered only when
//! it is stricter than the target the feature has: a draft never lowers a
//! bar.

use openlens_featuremap::Targets;
use serde::Serialize;

use super::{Completion, DAYS, Measures, PageHealth, Unread};
use crate::shares;

/// Shares and ratings closer than this are equal.
const EPSILON: f64 = 1e-9;
/// The target holds.
pub const MET: &str = "met";
/// The target is missed.
pub const MISSED: &str = "missed";
/// Nothing was measured, or it could not be read: never met.
pub const UNCHECKED: &str = "unchecked";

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
    /// For a share: the 95% interval of the value.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub interval: Option<(f64, f64)>,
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

/// Whether `measure` is a share, 0 to 1.
fn is_share(measure: &str) -> bool {
    matches!(measure, "completion" | "error_free_sessions")
}

/// A target of `measure`, as the map writes it: `80%`, `99.5%`, `2.5 s`.
#[must_use]
pub fn show_target(measure: &str, target: f64) -> String {
    if is_share(measure) {
        shares::limit(target)
    } else {
        show(measure, target)
    }
}

/// A value beside its target: a missed one never reads as met.
#[must_use]
pub fn show_beside(measure: &str, v: f64, target: f64) -> String {
    if is_share(measure) {
        shares::beside(v, target)
    } else {
        show(measure, v)
    }
}

/// A value of `measure` in words: `98%`, `99.5%`, `2.5 s`, `4.0 / 5`.
#[must_use]
pub fn show(measure: &str, v: f64) -> String {
    match measure {
        "completion" | "error_free_sessions" => shares::words(v),
        "lcp_p75_ms" => crate::vitals::show("LCP", v),
        "inp_p75_ms" => crate::vitals::show("INP", v),
        _ => format!("{v:.1} / 5"),
    }
}

/// The state of `value` against its target: `holds` says whether it is
/// met, `none` why there is no value (nothing when an unread sentence
/// already says it).
fn state(
    value: Option<f64>,
    holds: impl Fn(f64) -> bool,
    none: Option<String>,
) -> (&'static str, Option<String>) {
    match value {
        None => (UNCHECKED, none),
        Some(v) if holds(v) => (MET, None),
        Some(_) => (MISSED, None),
    }
}

/// A share target: `k` of `n` sessions; `kn` is none when they could not
/// be read (an unread sentence says so).
fn share(measure: &'static str, target: f64, kn: Option<(i64, i64)>) -> TargetCheck {
    let (k, n) = kn.unwrap_or((0, 0));
    let value = (n > 0).then(|| k.clamp(0, n) as f64 / n as f64);
    let (state, why) = state(
        value,
        |v| v >= target - EPSILON,
        kn.map(|_| format!("no session used it in the last {DAYS} days")),
    );
    TargetCheck {
        measure,
        label: label(measure),
        target,
        value,
        sample: n,
        interval: crate::stats::wilson(k, n),
        page: None,
        state,
        why,
    }
}

/// A speed target: each measured page at or under `target`. `pages`:
/// path, p75 and measurements, most used first; none when the speed could
/// not be read.
fn speed(
    measure: &'static str,
    target: f64,
    pages: Option<Vec<(&str, Option<f64>, i64)>>,
) -> TargetCheck {
    let measured: Vec<(&str, f64, i64)> = pages
        .iter()
        .flatten()
        .filter_map(|(p, v, n)| Some((*p, (*v)?, *n)))
        .collect();
    let judged = measured
        .iter()
        .find(|(_, v, _)| *v > target)
        .or_else(|| measured.iter().max_by(|a, b| a.1.total_cmp(&b.1)));
    let value = judged.map(|(_, v, _)| *v);
    let (state, why) = state(
        value,
        |v| v <= target,
        pages
            .as_ref()
            .map(|_| format!("no page of it was measured in the last {DAYS} days")),
    );
    TargetCheck {
        measure,
        label: label(measure),
        target,
        value,
        sample: judged.map_or(0, |(_, _, n)| *n),
        interval: None,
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
        let value = m.said.as_ref().and_then(|s| s.mean);
        let none = if m.said.is_none() {
            "the feedback could not be read right now".to_owned()
        } else {
            format!("no rating in the last {DAYS} days")
        };
        let (state, why) = state(value, |v| v >= target - EPSILON, Some(none));
        out.push(TargetCheck {
            measure: "rating",
            label: label("rating"),
            target,
            value,
            sample: m.said.as_ref().map_or(0, |s| s.rated),
            interval: None,
            page: None,
            state,
            why,
        });
    }
    out
}

/// A missed target in a sentence, with its value, target and sample; none
/// when it is not missed.
pub(super) fn missed(c: &TargetCheck) -> Option<String> {
    if c.state != MISSED {
        return None;
    }
    let v = c.value?;
    let (value, target, n) = (
        show_beside(c.measure, v, c.target),
        show_target(c.measure, c.target),
        c.sample,
    );
    let of = (v * n as f64).round();
    let page = c.page.as_deref().unwrap_or("its pages");
    Some(match c.measure {
        "completion" => format!(
            "{value} of the sessions that used it completed its task, under its target of {target} ({of} of {n}, last {DAYS} days)."
        ),
        "error_free_sessions" => format!(
            "{value} of the sessions that used it had no error on its pages, under its target of {target} ({of} of {n}, last {DAYS} days)."
        ),
        "lcp_p75_ms" => format!(
            "On {page}, one visit in four waits {value} or more for the main content, above its target of {target} ({n} measured, last {DAYS} days)."
        ),
        "inp_p75_ms" => format!(
            "On {page}, one click in four waits {value} or more for the page to respond, above its target of {target} ({n} measured, last {DAYS} days)."
        ),
        _ => format!(
            "Users rate it {v:.1} out of 5, under its target of {target} ({n} rated, last {DAYS} days)."
        ),
    })
}

/// The targets its last [`DAYS`] days support, each stricter than the one
/// the feature has.
pub(super) fn draft(m: &Measures) -> Targets {
    let t = &m.targets;
    let lost = |x: Unread| m.unread.contains(&x);
    let floor_share = |lo: f64| (lo * 100.0 + EPSILON).floor() / 100.0;
    let low = |k: i64, n: i64| crate::stats::wilson(k, n).map(|(lo, _)| floor_share(lo));
    let completion = m
        .completion
        .as_ref()
        .and_then(|c| low(c.completed, c.sessions))
        .filter(|d| *d > t.completion.unwrap_or(0.0) + EPSILON);
    let e = &m.errors;
    let error_free = (!lost(Unread::Errors))
        .then(|| low(e.sessions - e.with_errors.min(e.sessions), e.sessions))
        .flatten()
        .filter(|d| *d > t.error_free_sessions.unwrap_or(0.0) + EPSILON);
    let slowest = |f: fn(&PageHealth) -> Option<f64>, step: f64| {
        (!lost(Unread::Speed))
            .then(|| m.pages.iter().filter_map(f).reduce(f64::max))
            .flatten()
            .map(|v| (v / step).ceil() * step)
            .filter(|d| *d >= 1.0)
    };
    let max = openlens_featuremap::MAX_TARGET_MS;
    let lcp = slowest(|p| p.p75, 100.0).filter(|d| *d < t.lcp_p75_ms.unwrap_or(max) - EPSILON);
    let inp = slowest(|p| p.inp_p75, 50.0).filter(|d| *d < t.inp_p75_ms.unwrap_or(max) - EPSILON);
    let rating = m
        .said
        .as_ref()
        .and_then(|s| s.mean)
        .map(|x| (x * 2.0 + EPSILON).floor() / 2.0)
        .filter(|d| (1.0..=5.0).contains(d) && *d > t.rating.unwrap_or(0.0) + EPSILON);
    Targets {
        completion,
        error_free_sessions: error_free,
        lcp_p75_ms: lcp,
        inp_p75_ms: inp,
        rating,
    }
}
