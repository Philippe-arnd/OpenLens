//! A release compared with what ran before it in its environment (#522,
//! part 5 of #237; #1145, D-210): **numbers, never a verdict**. Each
//! measure comes with its value before and after, the difference, its 95%
//! interval, the p-value of a test and both sample sizes. Whether the
//! release is healthy is a finding, recorded by the owner or their agent
//! ([`crate::findings`]), and [`Report::finding`] carries it.
//!
//! [`compare`] is the one comparison: `releases.report`, the Releases page
//! and the board read it. What it is compared with is chosen by the caller
//! ([`crate::verdict_read::Against`]): the days before its first event (7
//! by default) or another release, and [`Report::baseline`] says which.
//!
//! What is compared ([`crate::verdict_read`] reads it):
//! - **KPIs**: sessions with an error, bounce rate, the value number
//!   (D-165) and sessions per user.
//! - **How people feel** (#1119): the share of *Not great* answers to the
//!   mood check.
//! - **Errors**: the error groups first seen in the release.
//! - **Web Vitals**: LCP, INP and CLS at p75. They have no interval: only
//!   the percentile and its sample are read.
//! - **Features**: the success rate of each feature with a success event.
//!   The ones the release's code change touched ([`Side::touched`], #576,
//!   D-095) are listed first; a feature in beta or retiring in the map
//!   says so (#1080, D-172).
//! - **Goals and guardrails** (production): the KPI with the bar the owner
//!   set. Missing that bar is a fact, and the note says so.
//! - **Each feature used** (#1366, D-397): the share of the people who used
//!   it, and the share of its sessions with an error on it.
//! - **Performance** (D-374): the share of the visits that did well.
//! - **Server routes** (#594), **process restarts** (#610) and **outgoing
//!   dependencies** (#608), when the release sent their stats.
//!
//! A measure says which way it is better, by definition, and whether its
//! change is clear ([`Check::clear`], D-397): when its interval leaves out
//! zero, and for no other reason.

use std::collections::BTreeMap;

use serde::Serialize;

use crate::anytime::{self, Counts, DEFAULT_EFFECT, DEFAULT_FALSE_ALARM};
use crate::audience::Audience;
use crate::findings::Finding;
use crate::goals::{Goal, kpi_info};
use crate::vitals;

mod clear;
mod sides;
pub use clear::{BETTER, Counts as Changes, WORSE, counts, each_once};
pub use sides::{server_side, set_stages};

/// Days before a release it is compared with when the caller names
/// nothing.
pub const BASELINE_DAYS: i64 = 7;
/// The vitals compared.
pub const VITALS: [&str; 3] = ["LCP", "INP", "CLS"];
/// New error groups listed one by one in [`Report::checks`]; every one is
/// counted, and in [`Side::new_errors`].
pub const NEW_ERRORS_LISTED: usize = 20;
/// What a release without a finding says.
pub const NOT_ANALYSED: &str = "Not analysed yet";

/// One Web Vital of a release.
#[derive(Debug, Clone, Default, Serialize)]
pub struct VitalP75 {
    /// LCP, INP or CLS.
    pub name: String,
    /// p75.
    pub p75: f64,
    /// Measurements.
    pub samples: i64,
}

/// One feature with a success event, in one release.
#[derive(Debug, Clone, Default, Serialize)]
pub struct FeatureUse {
    /// Feature key.
    pub feature: String,
    /// Sessions that used it.
    pub sessions: i64,
    /// Of those, sessions that reached its success event.
    pub succeeded: i64,
}

/// One feature of the map used in one release, with or without a success
/// event.
#[derive(Debug, Clone, Default, Serialize)]
pub struct UsedFeature {
    /// Feature key.
    pub feature: String,
    /// People who used it, counted as [`Side::user_days`].
    pub users: i64,
    /// Sessions that used it, those still open included.
    pub sessions: i64,
    /// Of those, sessions with an error on it.
    pub error_sessions: i64,
}

/// An error group first seen in a release.
#[derive(Debug, Clone, Default, Serialize)]
pub struct NewError {
    /// Fingerprint (normalised message @ source file), as on the Errors page.
    pub fingerprint: String,
    /// One real message.
    pub sample: String,
    /// Distinct users hit in the release.
    pub users: i64,
    /// Occurrences in the release.
    pub count: i64,
    /// Raised on the server (`$kind: server`, #593).
    #[serde(default)]
    pub server: bool,
}

/// The numbers of one release in one environment, over the last 90 days.
#[derive(Debug, Clone, Default, Serialize)]
pub struct Side {
    /// Release name.
    pub release: String,
    /// Distinct users (the team's own left out); with anonymous users, the
    /// average of its days (D-322).
    pub users: i64,
    /// The same, each counted once a day: what the sessions per user are
    /// taken from. 0 when not known, and `users` stands for it.
    #[serde(skip)]
    pub user_days: i64,
    /// Sessions.
    pub sessions: i64,
    /// Sessions with one interaction at most.
    pub bounced: i64,
    /// Sessions with an error.
    pub error_sessions: i64,
    /// Sessions quiet for 30 minutes: those the share with a completed
    /// task is taken of (D-252).
    pub ended_sessions: i64,
    /// Of those, sessions with a completed task.
    pub task_sessions: i64,
    /// Completed tasks.
    pub tasks: i64,
    /// The map declares success events: the value is task completion over
    /// [`Side::features`], else the share of sessions with a completed
    /// task (D-165).
    #[serde(default)]
    pub completion: bool,
    /// Mean length of the sessions that are not bounces, seconds.
    pub avg_secs: f64,
    /// LCP, INP and CLS at p75.
    pub vitals: Vec<VitalP75>,
    /// Features with a success event.
    pub features: Vec<FeatureUse>,
    /// Every feature of the map used.
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub used: Vec<UsedFeature>,
    /// Performance (D-374): the visits that sent a measure, and those that
    /// did well; none without one, or when a day of it has no value.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub performance: Option<crate::performance::Visits>,
    /// Error groups first seen in this release.
    pub new_errors: Vec<NewError>,
    /// Server routes (#594): requests, 5xx and durations per route.
    #[serde(default)]
    pub routes: Vec<crate::routes::RouteStat>,
    /// Runtime health (#610): none when the release sent no runtime stats.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub runtime: Option<crate::runtime::RuntimeStat>,
    /// Outgoing dependencies (#608): calls, failures and durations per
    /// external host; empty when the release sent no client stats.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub dependencies: Vec<crate::dependencies::DependencyStat>,
    /// The features its code change touched (#576, D-095), in map order:
    /// listed first. Empty when not known.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub touched: Vec<String>,
    /// The features the map says are in beta (#1080, D-172).
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub beta: Vec<String>,
    /// The features the map says are retiring (#1080, D-172).
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub retiring: Vec<String>,
    /// The answers to the mood check (#1119, D-179): *Not great*, *Okay*,
    /// *Great*.
    #[serde(skip_serializing_if = "no_answers")]
    pub mood: [i64; 3],
}

/// No answer to the mood check: not serialized.
fn no_answers(mood: &[i64; 3]) -> bool {
    mood.iter().all(|n| *n == 0)
}

fn share(n: i64, of: i64) -> f64 {
    n as f64 / of.max(1) as f64
}

impl Side {
    /// Share of sessions with an error.
    #[must_use]
    pub fn error_rate(&self) -> f64 {
        share(self.error_sessions, self.sessions)
    }
    /// Share of sessions that bounced.
    #[must_use]
    pub fn bounce_rate(&self) -> f64 {
        share(self.bounced, self.sessions)
    }
    /// Share of the sessions that are over with a completed task.
    #[must_use]
    pub fn task_rate(&self) -> f64 {
        share(self.task_sessions, self.ended_sessions)
    }
    /// Completed tasks per session.
    #[must_use]
    pub fn tasks_per_session(&self) -> f64 {
        share(self.tasks, self.sessions)
    }
    /// The value number (D-165): task completion over the features with a
    /// success event, else the share of sessions with a completed task.
    #[must_use]
    pub fn value(&self) -> crate::TaskValue {
        if self.completion {
            crate::TaskValue::new(
                self.features.iter().map(|f| f.sessions).sum(),
                self.features.iter().map(|f| f.succeeded).sum(),
                true,
            )
        } else {
            crate::TaskValue::new(self.ended_sessions, self.task_sessions, false)
        }
    }
    /// The people behind the shares of people: each once a day when that is
    /// known.
    fn people(&self) -> i64 {
        if self.user_days > 0 {
            self.user_days
        } else {
            self.users
        }
    }
    fn vital(&self, name: &str) -> Option<&VitalP75> {
        self.vitals.iter().find(|v| v.name == name)
    }
    fn used(&self, key: &str) -> Option<&UsedFeature> {
        self.used.iter().find(|f| f.feature == key)
    }
    fn feature(&self, key: &str) -> Option<&FeatureUse> {
        self.features.iter().find(|f| f.feature == key)
    }

    /// A goal KPI's value on this release, when the release gives one.
    fn kpi(&self, kpi: &str) -> Option<Value> {
        let mean = |v: f64| (self.sessions > 0).then(|| Value::number(v, Some(self.sessions)));
        let vital = |n: &str| self.vital(n).map(|v| Value::number(v.p75, Some(v.samples)));
        match kpi {
            "error_rate" => Value::share(self.error_sessions, self.sessions),
            "bounce_rate" => Value::share(self.bounced, self.sessions),
            "avg_secs" => mean(self.avg_secs),
            "tasks_per_session" => mean(self.tasks_per_session()),
            "task_completion" => Some(self.value())
                .filter(|v| v.completion)
                .and_then(|v| Value::share(v.completed, v.started)),
            "lcp_p75" => vital("LCP"),
            "inp_p75" => vital("INP"),
            "cls_p75" => vital("CLS"),
            k => {
                let f = self.feature(k.strip_prefix("success:")?)?;
                Value::share(f.succeeded, f.sessions)
            }
        }
    }
}

/// A measure on one side: its value, its sample, and for a share its
/// counts.
#[derive(Debug, Clone, Copy, PartialEq)]
pub(crate) struct Value {
    /// The value.
    pub v: f64,
    /// Its sample.
    pub n: Option<i64>,
    /// `(count, sample)` of a share.
    pub of: Option<(i64, i64)>,
}

impl Value {
    /// The share `k` of `n`; none with an empty sample.
    pub(crate) fn share(k: i64, n: i64) -> Option<Self> {
        (n > 0).then(|| Self {
            v: share(k.clamp(0, n), n),
            n: Some(n),
            of: Some((k.clamp(0, n), n)),
        })
    }

    /// A number with its sample.
    pub(crate) fn number(v: f64, n: Option<i64>) -> Self {
        Self { v, n, of: None }
    }
}

/// One measure compared: numbers, and no word on what they mean.
#[derive(Debug, Clone, Default, Serialize)]
pub struct Check {
    /// `kpi`, `mood`, `errors`, `vital`, `performance`, `feature`, `use`,
    /// `feature_errors`, `guardrail`, `goal`, `route` or `runtime`.
    pub kind: &'static str,
    /// The KPI key, vital, feature, route or error group.
    pub key: String,
    /// As shown.
    pub label: String,
    /// Before; none when there was nothing to read.
    pub previous: Option<f64>,
    /// On this release.
    pub current: f64,
    /// `current - previous`.
    pub difference: Option<f64>,
    /// The interval of the difference, for a share: valid at whatever moment
    /// it is read (#1095, D-243), so an agent may look after every deploy.
    /// It takes the sessions as independent: a few people with many of them
    /// can move the truth outside it. `evidence.compare` measures how much
    /// more they vary.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub interval: Option<(f64, f64)>,
    /// The p-value that goes with the interval, valid at every look too. A
    /// number, never a decision.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub p_value: Option<f64>,
    /// Which way the measure is better, by definition; none when neither is,
    /// as for the use of a feature that is retiring.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub higher_is_better: Option<bool>,
    /// [`BETTER`] or [`WORSE`] when the interval leaves out zero (D-397);
    /// none otherwise, and always without an interval. The size of the
    /// change, the sample and the age of the release play no part.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub clear: Option<&'static str>,
    /// The sample behind `current` (sessions, people, answers, requests,
    /// measurements), when known.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub n: Option<i64>,
    /// The sample behind `previous`.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub n_previous: Option<i64>,
    /// The values are shares (0 to 1).
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    pub share: bool,
    /// In plain words.
    pub note: String,
    /// The slowest request of a route in this release (#607, D-089), with
    /// its session when known.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub exemplar: Option<crate::routes::Exemplar>,
}

impl Check {
    /// `now` compared with `before`. The interval and the p-value are
    /// computed for two shares; `show` writes a value in the note.
    pub(crate) fn of(
        kind: &'static str,
        key: impl Into<String>,
        label: impl Into<String>,
        now: Value,
        before: Option<Value>,
        show: &dyn Fn(f64) -> String,
    ) -> Self {
        let label = label.into();
        let moved = before.and_then(|b| difference(now.of?, b.of?));
        let sample = |n: Option<i64>| n.map_or_else(String::new, |n| format!(" (n = {n})"));
        let note = match before {
            Some(b) => format!(
                "{label}: {}{} → {}{}",
                show(b.v),
                sample(b.n),
                show(now.v),
                sample(now.n)
            ),
            None => format!("{label}: {}{}", show(now.v), sample(now.n)),
        };
        Self {
            kind,
            key: key.into(),
            label,
            previous: before.map(|b| b.v),
            current: now.v,
            difference: before.map(|b| now.v - b.v),
            interval: moved.map(|m| m.0),
            p_value: moved.map(|m| m.1),
            higher_is_better: None,
            clear: None,
            n: now.n,
            n_previous: before.and_then(|b| b.n),
            share: now.of.is_some(),
            note,
            exemplar: None,
        }
    }
}

/// The always-valid interval and p-value of the difference between two
/// shares, each *k* of *n*, `now` less `before` (#1095, D-243), its trials
/// taken as independent. None when a side is empty.
pub(crate) fn difference(now: (i64, i64), before: (i64, i64)) -> Option<((f64, f64), f64)> {
    let counts = |(k, n): (i64, i64)| Counts::new(k as f64, n as f64);
    let e = anytime::difference(counts(before), counts(now), 1.0)?;
    Some((
        e.range(DEFAULT_EFFECT, DEFAULT_FALSE_ALARM),
        e.p_value(DEFAULT_EFFECT),
    ))
}

/// What a release was compared with.
#[derive(Debug, Clone, Default, Serialize, PartialEq, Eq)]
pub struct Baseline {
    /// Start, in the times' zone (`YYYY-MM-DD HH:MM`).
    pub from: String,
    /// End: the release's first event, or the last event of the release
    /// compared with.
    pub to: String,
    /// Days asked for; the length of the period for a release.
    pub days: i64,
    /// Sessions in it (the team's own left out).
    pub sessions: i64,
    /// The release compared with, when the caller named one.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub release: Option<String>,
}

/// A release compared with what ran before it.
#[derive(Debug, Clone, Default, Serialize)]
pub struct Report {
    /// Solo or normal (#1002, D-160): at most two people make these
    /// numbers, or more. It changes no number.
    pub audience: Audience,
    /// Release name.
    pub release: String,
    /// Environment.
    pub environment: String,
    /// What it is compared with, in words (`the 7 days before`, a
    /// release); none when nothing was there.
    pub previous_release: Option<String>,
    /// What the owner or their agent concluded (#1144): none while nobody
    /// did.
    pub finding: Option<Finding>,
    /// Hours since its first event.
    pub age_hours: i64,
    /// Its numbers.
    pub current: Side,
    /// The numbers before.
    pub previous: Option<Side>,
    /// The guardrails recorded for its commit before it shipped (#1089,
    /// D-247), each with its value then: read them first. Filled by
    /// `releases.report`.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub armed: Option<crate::impact::Armed>,
    /// Every measure compared.
    pub checks: Vec<Check>,
    /// How many measures changed clearly for the better (D-397), each
    /// counted once. Counts of measures, not what the release is worth.
    pub better: usize,
    /// How many changed clearly for the worse. The use of a feature counts
    /// here when it is used less.
    pub worse: usize,
    /// How many have an interval that holds zero.
    pub unclear: usize,
    /// How many have no interval: percentiles, means, rates per day, and
    /// those with nothing before.
    pub without_range: usize,
    /// Runtime health next to what ran before (#610): RSS and its growth,
    /// event-loop delay p99, restarts per day. Absent when the release
    /// sent no runtime stats.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub runtime: Option<crate::runtime::RuntimeShown>,
    /// Outgoing dependencies called on both sides (#608, D-090), most
    /// calls first.
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub dependencies: Vec<crate::dependencies::Compared>,
    /// The release's notes from the git host (#574, D-093): its merged
    /// pull requests grouped, or why they are not there. Filled by
    /// `releases.report`.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub notes: Option<crate::release_git::ReleaseNotes>,
    /// What it was compared with. Set by the reports read from the data.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub baseline: Option<Baseline>,
    /// The releases that touched each feature (#576), from the start of
    /// the baseline to this release, oldest first: what else can explain a
    /// difference. Set by the reports read from the data.
    #[serde(skip_serializing_if = "BTreeMap::is_empty")]
    pub touched_by: BTreeMap<String, Vec<String>>,
    /// The app outcomes behind the features it touched (#1077, D-171),
    /// each with those features. Filled by `releases.report`.
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub app_outcomes: Vec<crate::outcomes::Served>,
}

/// The check key of a value number (D-165): `task_completion`, else
/// `task_rate` (the share of sessions with a completed task).
#[must_use]
pub fn value_key(v: &crate::TaskValue) -> &'static str {
    if v.completion {
        "task_completion"
    } else {
        "task_rate"
    }
}

/// Compare `current` with `previous` (what ran before it in the same
/// environment), `age_hours` after the release's first event, for a
/// project of `audience`. `goals` apply in production only (the caller
/// passes none elsewhere). Without `previous`, the measures of the release
/// come alone.
#[must_use]
pub fn compare(
    audience: Audience,
    environment: &str,
    current: &Side,
    previous: Option<&Side>,
    age_hours: i64,
    goals: &[Goal],
) -> Report {
    let (c, p) = (current, previous);
    // The features the release touched lead the comparison (#576).
    let (mut checks, rest) = features(c, p);
    checks.extend(kpis(c, p));
    checks.extend(vital_checks(c, p));
    checks.extend(performance(c, p));
    checks.extend(rest);
    for g in goals {
        goal(g, c, p, &mut checks);
    }
    checks.extend(crate::routes::checks(
        &c.routes,
        p.map(|p| p.routes.as_slice()).unwrap_or_default(),
    ));
    if let Some(r) = &c.runtime {
        checks.extend(crate::runtime::check(r, p.and_then(|p| p.runtime.as_ref())));
    }
    checks.extend(used(c, p));
    checks.extend(c.new_errors.iter().take(NEW_ERRORS_LISTED).map(|e| Check {
        kind: "errors",
        key: e.fingerprint.clone(),
        label: "New error".into(),
        current: e.users as f64,
        note: format!(
            "New {}error: {} ({} users, {} times)",
            if e.server { "server " } else { "" },
            e.sample,
            e.users,
            e.count
        ),
        ..Check::default()
    }));
    let changes = counts(&checks);
    Report {
        audience,
        better: changes.better,
        worse: changes.worse,
        unclear: changes.unclear,
        without_range: changes.without_range,
        release: c.release.clone(),
        environment: environment.to_owned(),
        previous_release: p.map(|p| p.release.clone()),
        age_hours,
        current: c.clone(),
        previous: p.cloned(),
        armed: None,
        checks,
        runtime: c
            .runtime
            .as_ref()
            .map(|cr| crate::runtime::shown(cr, p.and_then(|p| p.runtime.as_ref()))),
        dependencies: p
            .map(|p| crate::dependencies::compared(&c.dependencies, &p.dependencies))
            .unwrap_or_default(),
        ..Report::default()
    }
}

/// The KPIs and the answers to the mood check.
fn kpis(c: &Side, p: Option<&Side>) -> Vec<Check> {
    let mut out = Vec::new();
    let mut add = |kind, key: &str, label: &str, up: bool, of: &dyn Fn(&Side) -> (i64, i64)| {
        let of = |s: &Side| {
            let (k, n) = of(s);
            Value::share(k, n)
        };
        if let Some(now) = of(c) {
            let check = Check::of(kind, key, label, now, p.and_then(of), &crate::shares::words);
            out.push(check.toward(up));
        }
    };
    add("kpi", "error_rate", "Sessions with errors", false, &|s| {
        (s.error_sessions, s.sessions)
    });
    add("kpi", "bounce_rate", "Bounce rate", false, &|s| {
        (s.bounced, s.sessions)
    });
    // The value number (D-165): task completion, else the share of
    // sessions with a completed task.
    let v = c.value();
    add("kpi", value_key(&v), v.label(), true, &|s| {
        let v = s.value();
        (v.completed, v.started)
    });
    // How people feel (#1119, D-179): each answer is a person's, and fewer
    // than 3 are never shown.
    if c.mood.iter().sum::<i64>() >= crate::accounts::MIN_USERS {
        add("mood", "not_great", "Not great answers", false, &|s| {
            let n: i64 = s.mood.iter().sum();
            if n < crate::accounts::MIN_USERS {
                (0, 0)
            } else {
                (s.mood[0], n)
            }
        });
    }
    let per_user = |s: &Side| {
        let n = s.people();
        (n > 0).then(|| Value::number(share(s.sessions, n), Some(n)))
    };
    if let Some(now) = per_user(c) {
        out.push(Check::of(
            "kpi",
            "sessions_per_user",
            "Sessions per user",
            now,
            p.and_then(per_user),
            &|v| format!("{v:.1}"),
        ));
    }
    out
}

/// Performance (D-374): the share of the visits that did well.
fn performance(c: &Side, p: Option<&Side>) -> Option<Check> {
    let of = |s: &Side| {
        let v = s.performance.as_ref()?;
        Value::share(v.good, v.visits)
    };
    let check = Check::of(
        "performance",
        "performance",
        "Performance",
        of(c)?,
        p.and_then(of),
        &crate::shares::words,
    );
    Some(check.toward(true))
}

/// For each feature used on a side: the share of the people who used it,
/// then the share of its sessions with an error on it. Used less is worse,
/// a definition the reader is told of, but for a feature that is retiring:
/// its use has no better side.
fn used(c: &Side, p: Option<&Side>) -> Vec<Check> {
    let gone = p.into_iter().flat_map(|p| &p.used);
    let gone = gone.filter(|f| c.used(&f.feature).is_none());
    let mut out = Vec::new();
    for key in c.used.iter().chain(gone).map(|f| f.feature.as_str()) {
        let words = &crate::shares::words;
        let people = |s: &Side| Value::share(s.used(key).map_or(0, |f| f.users), s.people());
        if let Some(now) = people(c) {
            let label = format!("People who used {key}");
            let check = Check::of("use", key, label, now, p.and_then(people), words);
            let retiring = c.retiring.iter().any(|k| k == key);
            out.push(if retiring { check } else { check.toward(true) });
        }
        let errors = |s: &Side| {
            let f = s.used(key)?;
            Value::share(f.error_sessions, f.sessions)
        };
        if let Some(now) = errors(c) {
            let label = format!("Sessions with errors on {key}");
            let check = Check::of("feature_errors", key, label, now, p.and_then(errors), words);
            out.push(check.toward(false));
        }
    }
    out
}

/// The Web Vitals at p75.
fn vital_checks(c: &Side, p: Option<&Side>) -> Vec<Check> {
    let of = |s: &Side, name: &str| s.vital(name).map(|v| Value::number(v.p75, Some(v.samples)));
    VITALS
        .into_iter()
        .filter_map(|name| {
            let mut ch = Check::of(
                "vital",
                name,
                format!("{name} p75"),
                of(c, name)?,
                p.and_then(|p| of(p, name)),
                &|v| vitals::show(name, v),
            );
            // The public ratings are a definition, not a judgement (D-200).
            ch.note
                .push_str(&format!(", rated {}", vitals::rating(name, ch.current)));
            Some(ch.toward(false))
        })
        .collect()
}

/// The success rate of each feature with a success event used on the
/// release, as `(touched, the rest)`. The features the release touched
/// (#576) are in their order, and one without a rate says so.
fn features(c: &Side, p: Option<&Side>) -> (Vec<Check>, Vec<Check>) {
    let one = |f: &FeatureUse, touched: bool| {
        let stage = if c.beta.contains(&f.feature) {
            " (beta)"
        } else if c.retiring.contains(&f.feature) {
            " (retiring)"
        } else {
            ""
        };
        let changed = if touched {
            " (changed in this release)"
        } else {
            ""
        };
        let before = p
            .and_then(|p| p.feature(&f.feature))
            .and_then(|f| Value::share(f.succeeded, f.sessions));
        let check = Check::of(
            "feature",
            f.feature.clone(),
            format!("Success rate of {}{stage}{changed}", f.feature),
            Value::share(f.succeeded, f.sessions)?,
            before,
            &crate::shares::words,
        );
        Some(check.toward(true))
    };
    let touched = c
        .touched
        .iter()
        .map(|key| {
            c.feature(key)
                .and_then(|f| one(f, true))
                .unwrap_or_else(|| Check {
                    kind: "feature",
                    key: key.clone(),
                    label: format!("{key} (changed in this release)"),
                    note: format!(
                        "{key} was changed in this release and has no success rate on it: no \
                         success event, or no session."
                    ),
                    ..Check::default()
                })
        })
        .collect();
    let rest = c
        .features
        .iter()
        .filter(|f| !c.touched.contains(&f.feature))
        .filter_map(|f| one(f, false))
        .collect();
    (touched, rest)
}

/// A goal's guardrails and its KPI, with the bar the owner set.
fn goal(g: &Goal, c: &Side, p: Option<&Side>, checks: &mut Vec<Check>) {
    let mut add = |kind, kpi: &str, bar: &dyn Fn(f64) -> String| {
        let Some(now) = c.kpi(kpi) else {
            return;
        };
        let (label, higher_is_better, _) = kpi_info(kpi);
        let mut ch = Check::of(kind, kpi, label, now, p.and_then(|p| p.kpi(kpi)), &|v| {
            format!("{v:.3}")
        });
        ch.note.push_str(&bar(now.v));
        checks.push(ch.toward(higher_is_better));
    };
    for gr in &g.guardrails {
        add("guardrail", &gr.kpi, &|v| {
            let crossed = if gr.breached(v) { ", breached" } else { "" };
            format!(" (guardrail {:.3}{crossed})", gr.limit)
        });
    }
    add("goal", &g.kpi, &|_| format!(" (target {:.3})", g.target));
}

#[cfg(test)]
mod tests;
