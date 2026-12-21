//! Short releases judged together (#1031, D-162): with a deploy on every
//! merge, most releases are superseded before they are due (D-067), so
//! walking an environment's releases oldest first, a release not due on
//! its own is joined with the next ones until the group is due: a
//! **batch** ([`cut`]). A release due on its own is a batch of one, so a
//! project that ships slowly is judged as before.
//!
//! A batch's numbers are its releases' together ([`merge`]); it is
//! compared with the days before its first event (read by
//! [`crate::verdict_read`]), and a check that got worse names the
//! releases it can come from ([`attribute`]).

use std::ops::Range;

use chrono::{DateTime, Utc};
use serde::Serialize;

use super::{
    Check, DUE_HOURS, FeatureUse, MIN_SESSIONS, MIN_USERS, Outcome, Report, Side, Verdict,
};
use crate::dependencies::DependencyStat;
use crate::routes::RouteStat;
use crate::runtime::RuntimeStat;

/// Days before a batch it is compared with.
pub const BASELINE_DAYS: i64 = 7;
/// Days read instead when [`BASELINE_DAYS`] hold fewer than
/// [`MIN_SESSIONS`] sessions.
pub const WIDE_BASELINE_DAYS: i64 = 28;
/// Releases in one batch at most: a batch this long is closed even when
/// it is not due, and judged once it is a day old.
pub const MAX_BATCH: usize = 50;
/// Releases named in one reason at most.
const NAMED: usize = 5;

/// The releases judged together (#1031, D-162).
#[derive(Debug, Clone, Default, Serialize, PartialEq, Eq)]
pub struct Batch {
    /// Its first release.
    pub first: String,
    /// Its last release.
    pub last: String,
    /// Every release of the batch, oldest first (one when the release was
    /// due on its own).
    pub releases: Vec<String>,
    /// On a regressed batch of several releases: the releases its worse
    /// checks name, oldest first.
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub candidates: Vec<String>,
}

impl Batch {
    /// Whether a regression of this batch counts against `release` as one
    /// failed change: the earliest release it can come from (a batch of one
    /// is its release).
    #[must_use]
    pub fn culprit(&self, release: &str) -> bool {
        if self.releases.len() < 2 {
            return true;
        }
        self.candidates.first().unwrap_or(&self.first) == release
    }
}

/// The days a batch is compared with (#1031, D-162).
#[derive(Debug, Clone, Default, Serialize, PartialEq, Eq)]
pub struct Baseline {
    /// Start, in the times' zone (`YYYY-MM-DD HH:MM`).
    pub from: String,
    /// End: the batch's first event.
    pub to: String,
    /// [`BASELINE_DAYS`], or [`WIDE_BASELINE_DAYS`] when those were short.
    pub days: i64,
    /// Sessions in those days (the team's own left out).
    pub sessions: i64,
}

/// The batches of an environment's releases, oldest first, as index
/// ranges into `starts` (each release's first event, oldest first) and
/// `counts` (its sessions and users): a release not due on its own (the
/// D-067 rule: [`MIN_SESSIONS`] sessions and [`MIN_USERS`] users, users
/// not needed for a `solo` audience, or [`DUE_HOURS`] before the next
/// release's first event, or `now` for the newest) is joined with the next
/// ones until the group is due, at most [`MAX_BATCH`] releases. Users are
/// summed: a person on two releases counts twice here, never in the
/// verdict. One pass over the releases.
#[must_use]
pub fn cut(
    starts: &[DateTime<Utc>],
    counts: &[(i64, i64)],
    solo: bool,
    now: DateTime<Utc>,
) -> Vec<Range<usize>> {
    let n = starts.len().min(counts.len());
    let mut out = Vec::new();
    let mut i = 0;
    while i < n {
        let start = starts.get(i).copied().unwrap_or(now);
        let (mut sessions, mut users) = (0_i64, 0_i64);
        let mut j = i;
        loop {
            let (s, u) = counts.get(j).copied().unwrap_or_default();
            sessions = sessions.saturating_add(s);
            users = users.saturating_add(u);
            let end = starts.get(j + 1).copied().unwrap_or(now);
            let sampled = sessions >= MIN_SESSIONS && (solo || users >= MIN_USERS);
            let long = (end - start).num_hours() >= DUE_HOURS;
            if sampled || long || j + 1 >= n || j + 1 - i >= MAX_BATCH {
                break;
            }
            j += 1;
        }
        out.push(i..j + 1);
        i = j + 1;
    }
    out
}

/// How a batch is named in its reasons: its release when it is one,
/// `first to last (N releases)` otherwise.
#[must_use]
pub fn label(releases: &[String]) -> String {
    match releases {
        [] => String::new(),
        [one] => one.clone(),
        [first, .., last] => format!("{first} to {last} ({} releases)", releases.len()),
    }
}

/// The side of a batch: its releases' sides (oldest first, each with the
/// features its release touched) together. Sessions, errors and tasks are
/// summed; users are summed too (the caller replaces them, and the Web
/// Vitals, with the batch's own when it reads them); each new error group
/// keeps the release it first appeared in. One side is returned as it is.
#[must_use]
pub fn merge(parts: Vec<Side>) -> Side {
    if parts.len() < 2 {
        return parts.into_iter().next().unwrap_or_default();
    }
    let names: Vec<String> = parts.iter().map(|p| p.release.clone()).collect();
    let mut out = Side {
        release: label(&names),
        releases: names,
        ..Side::default()
    };
    let (mut secs, mut long) = (0.0, 0_i64);
    let mut vitals: Vec<(String, f64, i64)> = Vec::new();
    for p in &parts {
        out.users = out.users.saturating_add(p.users);
        out.sessions = out.sessions.saturating_add(p.sessions);
        out.bounced = out.bounced.saturating_add(p.bounced);
        out.error_sessions = out.error_sessions.saturating_add(p.error_sessions);
        out.task_sessions = out.task_sessions.saturating_add(p.task_sessions);
        out.tasks = out.tasks.saturating_add(p.tasks);
        let n = p.sessions.saturating_sub(p.bounced).max(0);
        secs += p.avg_secs * n as f64;
        long = long.saturating_add(n);
        for v in &p.vitals {
            match vitals.iter_mut().find(|(name, _, _)| *name == v.name) {
                Some(x) => {
                    x.1 += v.p75 * v.samples as f64;
                    x.2 = x.2.saturating_add(v.samples);
                }
                None => vitals.push((v.name.clone(), v.p75 * v.samples as f64, v.samples)),
            }
        }
        for f in &p.features {
            match out.features.iter_mut().find(|x| x.feature == f.feature) {
                Some(x) => {
                    x.sessions = x.sessions.saturating_add(f.sessions);
                    x.succeeded = x.succeeded.saturating_add(f.succeeded);
                }
                None => out.features.push(FeatureUse {
                    feature: f.feature.clone(),
                    sessions: f.sessions,
                    succeeded: f.succeeded,
                }),
            }
        }
        for e in &p.new_errors {
            let mut e = e.clone();
            if e.release.is_empty() {
                e.release.clone_from(&p.release);
            }
            out.new_errors.push(e);
        }
        for t in &p.touched {
            if !out.touched.contains(t) {
                out.touched.push(t.clone());
            }
        }
        out.touched_by.push((p.release.clone(), p.touched.clone()));
    }
    out.avg_secs = if long > 0 { secs / long as f64 } else { 0.0 };
    out.vitals = vitals
        .into_iter()
        .map(|(name, sum, samples)| super::VitalP75 {
            name,
            p75: if samples > 0 {
                sum / samples as f64
            } else {
                0.0
            },
            samples,
        })
        .collect();
    server_side(&mut out, &parts);
    out
}

/// `into`'s server routes, runtime and outgoing dependencies: those of
/// `parts` together. They are measured per release, so a batch's
/// baseline takes them from the releases that ran in its days.
pub fn server_side(into: &mut Side, parts: &[Side]) {
    let mut routes: Vec<RouteStat> = Vec::new();
    let mut hosts: Vec<DependencyStat> = Vec::new();
    let mut runtime: Option<RuntimeStat> = None;
    for p in parts {
        for r in &p.routes {
            match routes.iter_mut().find(|x| x.name() == r.name()) {
                Some(x) => x.merge(r),
                None => routes.push(r.clone()),
            }
        }
        for h in &p.dependencies {
            match hosts.iter_mut().find(|x| x.host == h.host) {
                Some(x) => merge_host(x, h),
                None => hosts.push(h.clone()),
            }
        }
        if let Some(r) = &p.runtime {
            runtime = Some(match runtime {
                Some(mut x) => {
                    merge_runtime(&mut x, r);
                    x
                }
                None => r.clone(),
            });
        }
    }
    into.routes = routes;
    into.dependencies = hosts;
    into.runtime = runtime;
}

fn merge_host(a: &mut DependencyStat, b: &DependencyStat) {
    a.calls = a.calls.saturating_add(b.calls);
    a.errors = a.errors.saturating_add(b.errors);
    a.no_response = a.no_response.saturating_add(b.no_response);
    a.sum_ms = a.sum_ms.saturating_add(b.sum_ms);
    a.max_ms = a.max_ms.max(b.max_ms);
    if a.buckets.len() < b.buckets.len() {
        a.buckets.resize(b.buckets.len(), 0);
    }
    for (x, y) in a.buckets.iter_mut().zip(&b.buckets) {
        *x = x.saturating_add(*y);
    }
}

fn larger(a: Option<f64>, b: Option<f64>) -> Option<f64> {
    match (a, b) {
        (Some(x), Some(y)) => Some(x.max(y)),
        (x, y) => x.or(y),
    }
}

/// Restarts and hours added up (the restarts check is a rate per day),
/// the largest memory and event-loop delay kept: shown only.
fn merge_runtime(a: &mut RuntimeStat, b: &RuntimeStat) {
    a.starts = a.starts.saturating_add(b.starts);
    a.restarts = a.restarts.saturating_add(b.restarts);
    a.hours += b.hours;
    a.rss_max_bytes = a.rss_max_bytes.max(b.rss_max_bytes);
    a.heap_used_max_bytes = a.heap_used_max_bytes.max(b.heap_used_max_bytes);
    a.loop_delay_p50_ms = larger(a.loop_delay_p50_ms, b.loop_delay_p50_ms);
    a.loop_delay_p99_ms = larger(a.loop_delay_p99_ms, b.loop_delay_p99_ms);
}

/// The releases of the batch `c` that touched `feature` (#576), in order.
fn touching(c: &Side, feature: &str) -> Vec<String> {
    c.touched_by
        .iter()
        .filter(|(_, fs)| fs.iter().any(|f| f == feature))
        .map(|(r, _)| r.clone())
        .collect()
}

/// The releases a worse check of the batch `c` can come from: a new error
/// group's first release; for a feature, or a route that is a feature's
/// key action, the releases that touched it. Empty when nothing narrows
/// it down.
fn named(c: &Side, x: &Check) -> Vec<String> {
    match x.kind {
        "errors" => c
            .new_errors
            .iter()
            .find(|e| e.fingerprint == x.key && !e.release.is_empty())
            .map(|e| vec![e.release.clone()])
            .unwrap_or_default(),
        "feature" => touching(c, &x.key),
        "route" => {
            let name = x.key.split_once(':').map_or(x.key.as_str(), |(_, n)| n);
            let Some(r) = c.routes.iter().find(|r| r.name() == name) else {
                return Vec::new();
            };
            let features: Vec<&String> = r.key_of.iter().chain(&r.shared_with).collect();
            c.releases
                .iter()
                .filter(|rel| {
                    features
                        .iter()
                        .any(|f| touching(c, f).iter().any(|t| t == *rel))
                })
                .cloned()
                .collect()
        }
        _ => Vec::new(),
    }
}

fn listed(names: &[String]) -> String {
    let shown: Vec<&str> = names.iter().take(NAMED).map(String::as_str).collect();
    match names.len().saturating_sub(NAMED) {
        0 => shown.join(", "),
        more => format!("{} and {more} more", shown.join(", ")),
    }
}

/// Name, on each worse check of a batch of several releases, the releases
/// it can come from: in [`Check::candidates`] and at the end of its note
/// (which its reason repeats). Outside a batch, nothing changes.
pub(super) fn attribute(c: &Side, checks: &mut [Check]) {
    if c.releases.len() < 2 {
        return;
    }
    for x in checks
        .iter_mut()
        .filter(|x| x.judged && x.outcome == Outcome::Worse)
    {
        let found = named(c, x);
        let suffix = match found.as_slice() {
            [] => format!(
                " (one of the {} releases judged together: {})",
                c.releases.len(),
                listed(&c.releases)
            ),
            [one] => format!(" (in {one})"),
            many => format!(" (in one of {})", listed(many)),
        };
        x.note.push_str(&suffix);
        x.candidates = if found.is_empty() {
            c.releases.clone()
        } else {
            found
        };
    }
}

/// Where a new error group of the batch `c` first appeared, for a
/// low-confidence reason: ` (in v3)`, or nothing outside a batch.
pub(super) fn first_in(c: &Side, release: &str) -> String {
    if c.releases.len() < 2 || release.is_empty() {
        String::new()
    } else {
        format!(" (in {release})")
    }
}

/// The releases of a regressed batch its worse checks name, oldest first;
/// empty otherwise.
#[must_use]
pub fn candidates(r: &Report, releases: &[String]) -> Vec<String> {
    if r.verdict != Some(Verdict::Regressed) || releases.len() < 2 {
        return Vec::new();
    }
    releases
        .iter()
        .filter(|n| {
            r.checks
                .iter()
                .any(|x| x.judged && x.outcome == Outcome::Worse && x.candidates.contains(n))
        })
        .cloned()
        .collect()
}

/// A baseline still short over [`WIDE_BASELINE_DAYS`] (fewer than
/// [`MIN_SESSIONS`] sessions) cannot clear a batch: a verdict that would
/// say nothing got worse is inconclusive instead, with the reason. A
/// regression, of low confidence or not, stands: a new error group needs
/// no baseline.
pub fn short_baseline(r: &mut Report, b: &Baseline) {
    let clears = matches!(
        r.verdict,
        Some(Verdict::Healthy | Verdict::NoRegressionSeenLowConfidence | Verdict::Inconclusive)
    );
    if b.sessions >= MIN_SESSIONS || !clears {
        return;
    }
    r.verdict = Some(Verdict::Inconclusive);
    r.reasons = vec![format!(
        "Too little traffic before it to compare with: {} sessions in the {} days before {} \
         ({MIN_SESSIONS} needed).",
        b.sessions, b.days, b.to
    )];
}

#[cfg(test)]
mod tests {
    use super::super::{NewError, compare};
    use super::*;

    fn at(h: i64) -> DateTime<Utc> {
        DateTime::<Utc>::UNIX_EPOCH + chrono::Duration::hours(h)
    }

    /// Releases shipped every 20 minutes with 10 sessions each are cut
    /// into batches that each reach the sample; releases a day apart, or
    /// with enough traffic, are batches of one.
    #[test]
    fn short_releases_are_cut_into_due_batches_and_long_ones_stay_alone() {
        let now = at(1000);
        let starts: Vec<DateTime<Utc>> = (0..6)
            .map(|i| at(990) + chrono::Duration::minutes(20 * i))
            .collect();
        let cuts = cut(&starts, &[(10, 4); 6], false, now);
        assert!(cuts.len() < starts.len(), "{cuts:?}");
        assert!(cuts.iter().all(|c| c.len() > 1), "{cuts:?}");
        assert_eq!(cuts.iter().map(|c| c.len()).sum::<usize>(), starts.len());
        let long: Vec<DateTime<Utc>> = (0..4).map(|i| at(900 + 25 * i)).collect();
        let cuts = cut(&long, &[(5, 1); 4], false, now);
        assert!(cuts.iter().all(|c| c.len() == 1), "{cuts:?}");
        let busy = cut(&starts, &[(40, 10); 6], false, now);
        assert!(busy.iter().all(|c| c.len() == 1), "{busy:?}");
        // A solo audience needs no users: the same sessions batch sooner.
        let solo = cut(&starts, &[(10, 1); 6], true, now);
        let normal = cut(&starts, &[(10, 1); 6], false, now);
        assert!(solo.len() > normal.len(), "{solo:?} {normal:?}");
    }

    fn side(release: &str, sessions: i64, bad: i64, touched: &[&str]) -> Side {
        Side {
            release: release.into(),
            users: 4,
            sessions,
            bounced: sessions / 4,
            error_sessions: bad,
            task_sessions: sessions / 2,
            tasks: sessions,
            avg_secs: 60.0,
            touched: touched.iter().map(|t| (*t).to_owned()).collect(),
            ..Side::default()
        }
    }

    /// A new error group of a batch names the release it first appeared
    /// in; an error spike, which no release's change explains, names them
    /// all.
    #[test]
    fn a_regression_in_a_batch_names_its_candidate_releases() {
        let mut parts: Vec<Side> = ["v1", "v2", "v3", "v4"]
            .iter()
            .map(|r| side(r, 12, 0, &[]))
            .collect();
        if let Some(p) = parts.get_mut(2) {
            p.new_errors.push(NewError {
                fingerprint: "TypeError: x @ app.js".into(),
                sample: "TypeError: x".into(),
                users: 3,
                count: 5,
                server: false,
                release: String::new(),
            });
        }
        let batch = merge(parts);
        assert_eq!(batch.sessions, 48);
        let before = side("the 7 days before", 400, 4, &[]);
        let r = compare("production", &batch, Some(&before), 30, &[]);
        assert_eq!(r.verdict, Some(Verdict::Regressed), "{:?}", r.reasons);
        let new = r.checks.iter().find(|c| c.kind == "errors");
        assert_eq!(new.map(|c| c.candidates.clone()), Some(vec!["v3".into()]));
        assert!(
            r.reasons.iter().any(|x| x.contains("(in v3)")),
            "{:?}",
            r.reasons
        );
        let names = batch.releases.clone();
        assert_eq!(candidates(&r, &names), vec!["v3".to_owned()]);

        let spike = merge(["v1", "v2"].iter().map(|n| side(n, 20, 10, &[])).collect());
        let r = compare("production", &spike, Some(&before), 30, &[]);
        let worse = r.checks.iter().find(|c| c.key == "error_rate");
        assert_eq!(worse.map(|c| c.candidates.len()), Some(2), "{:?}", r.checks);
        // One release alone: no attribution, as before.
        let one = side("v9", 40, 20, &[]);
        let r = compare("production", &one, Some(&before), 30, &[]);
        assert!(r.checks.iter().all(|c| c.candidates.is_empty()));
    }

    /// A baseline still short over 28 days cannot clear a batch, but a new
    /// error group still makes it regressed.
    #[test]
    fn a_short_baseline_cannot_clear_a_batch() {
        let quiet = side("v2", 40, 0, &[]);
        let thin = side("the 28 days before", 5, 0, &[]);
        let short = Baseline {
            days: WIDE_BASELINE_DAYS,
            sessions: thin.sessions,
            ..Baseline::default()
        };
        let mut r = compare("production", &quiet, Some(&thin), 30, &[]);
        short_baseline(&mut r, &short);
        assert_eq!(r.verdict, Some(Verdict::Inconclusive), "{:?}", r.reasons);
        let mut broken = quiet.clone();
        broken.new_errors.push(NewError {
            fingerprint: "E @ a.js".into(),
            sample: "E".into(),
            users: 3,
            count: 3,
            server: false,
            release: String::new(),
        });
        let mut r = compare("production", &broken, Some(&thin), 30, &[]);
        short_baseline(&mut r, &short);
        assert_eq!(r.verdict, Some(Verdict::Regressed), "{:?}", r.reasons);
    }
}
