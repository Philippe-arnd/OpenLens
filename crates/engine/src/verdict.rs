//! The verdict of a release (#522, part 5 of #237, D-067): once a release
//! has enough traffic, or is a day old, it is judged **healthy**,
//! **regressed** or **inconclusive** against the release before it in the
//! same environment. Below the traffic the tests need, it is judged with
//! **low confidence** on what a handful of sessions can show (#952,
//! D-151): new error groups, a Web Vital rating that drops and fewer
//! sessions with a completed task ([`low_confidence`]).
//!
//! Since #1031 (D-162) the releases read from the data are judged in
//! **batches**: a release too short to judge alone is joined with the
//! next ones until the group is due, and a batch is compared with the 7
//! days before its first event (28 when those are short) instead of the
//! release before (`verdict/batch.rs`). The comparison is the same: only its two
//! sides change, and a check that got worse names its candidate releases.
//!
//! [`compare`] is the one release-versus-release comparison: the Releases
//! page, `releases.list`, `releases.report`, the digest and the board's
//! *release regression* card (which the hourly alerts turn into an
//! incident, #227) all read it. The card uses its error rule,
//! [`errors_regressed`], unchanged.
//!
//! What is compared ([`crate::verdict_read`] reads it):
//! - **KPIs**: sessions with an error (the card's rule), bounce rate and
//!   the share of sessions with a completed task (a two-proportion test at
//!   [`stats::ALPHA`] and at least [`MIN_MOVE`]); sessions per user, shown
//!   only (traffic follows the rollout, not the release).
//! - **Errors**: error groups first seen in the release, hitting at least
//!   [`NEW_ERROR_USERS`] users (as the hourly alert counts a new error).
//! - **Web Vitals**: LCP, INP and CLS at p75, worse when the rating drops
//!   (good, needs improvement, poor).
//! - **Features**: the success rate of each feature with a success
//!   event, worse when it drops by [`MIN_FEATURE_DROP`] or more,
//!   significantly: under the Benjamini–Hochberg cutoff of all the
//!   features compared, at a 5% false discovery rate (D-109). The features the release's code change touched
//!   ([`Side::touched`], #576, D-095) are judged and listed first, before
//!   every other check, with the same thresholds; one that cannot be
//!   compared says so.
//! - **Goals and guardrails** (production): a guardrail breached by the
//!   release and not by the one before is a regression; a goal's KPI moving
//!   toward or away from its target is shown, not judged.
//! - **Server routes** (#594, D-083): a route's 5xx share and p95, when it
//!   has enough requests on both releases ([`crate::routes::checks`]).
//! - **Runtime** (#610, D-087): process restarts per day, judged only when
//!   they go up significantly (a crash loop, [`crate::runtime::check`]);
//!   the largest RSS, its growth and the event-loop delay p99 are shown in
//!   [`Report::runtime`], never judged.
//! - **Outgoing dependencies** (#608, D-090): a host that fails more or
//!   got slower is listed in [`Report::dependencies`], shown, never
//!   judged: a dependency's trouble is usually not the release's fault.
//!
//! The map's stages (#1080, D-172, `verdict/stages.rs`): a retiring
//! feature's success rate is shown, not judged; when only beta features
//! got worse, the verdict is *regressed (low confidence)*; and a drop of
//! the value number that came from them alone is shown, not judged.
//!
//! The answers to the mood check (#1119, D-179, `verdict/mood.rs`): the
//! share of *Not great* answers, with floors of its own. Under 3 answers a
//! side it is not judged, and the verdict says so; up to 30, a rise of 10
//! points gives at most *regressed (low confidence)*, at once; from 30 a
//! side, a rise of 10 points that is significant makes it regressed.

use serde::Serialize;

use crate::goals::{Goal, Guardrail, kpi_info};
use crate::insights::MIN_GROUP;
use crate::stats::{self, ALPHA, MIN_SESSIONS};
use crate::vitals;

mod low_confidence;
pub use low_confidence::low_confidence;
use low_confidence::{few, low_reasons};
mod solo;
pub use solo::compare;
mod stages;
pub use stages::set_stages;
mod batch;
mod mood;
pub(crate) use batch::listed;
pub use batch::{
    BASELINE_DAYS, Baseline, Batch, MAX_BATCH, Sample, WIDE_BASELINE_DAYS, candidates, cut, label,
    merge, server_side, short_baseline,
};
pub use mood::MIN_MOOD_RISE;

/// Hours after which a release is judged whatever its traffic.
pub const DUE_HOURS: i64 = 24;
/// Users a release needs (with [`MIN_SESSIONS`] sessions) to be judged
/// before [`DUE_HOURS`].
pub const MIN_USERS: i64 = MIN_GROUP;
/// Users a new error group must hit to count (the hourly alert's rule).
pub const NEW_ERROR_USERS: i64 = 2;
/// Smallest move of a share (bounce, tasks) that counts as worse.
pub const MIN_MOVE: f64 = 0.05;
/// Smallest drop of a feature's success rate that counts as worse.
pub const MIN_FEATURE_DROP: f64 = 0.10;
/// The vitals judged.
pub const VITALS: [&str; 3] = ["LCP", "INP", "CLS"];
/// Measurements per side a low-confidence verdict needs to compare a Web
/// Vital or the share of sessions with a completed task (#952, D-151).
pub const LOW_CONFIDENCE_MIN: i64 = 3;

/// What a release is judged.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum Verdict {
    /// Nothing got worse than the release before, with enough traffic on
    /// both.
    Healthy,
    /// Something got worse: the reasons say what.
    Regressed,
    /// Too little traffic, or no earlier release to compare with.
    Inconclusive,
    /// Too little traffic for the tests, but a new error group, a Web
    /// Vital rating that dropped or fewer sessions with a completed task
    /// than on the release before (#952, D-151).
    RegressedLowConfidence,
    /// Too little traffic for the tests, and none of the low-confidence
    /// signs (#952, D-151): not a claim that it is healthy.
    NoRegressionSeenLowConfidence,
}

impl Verdict {
    /// As shown.
    #[must_use]
    pub fn label(self) -> &'static str {
        match self {
            Self::Healthy => "healthy",
            Self::Regressed => "regressed",
            Self::Inconclusive => "inconclusive",
            Self::RegressedLowConfidence => "regressed_low_confidence",
            Self::NoRegressionSeenLowConfidence => "no_regression_seen_low_confidence",
        }
    }

    /// In plain words, for a page.
    #[must_use]
    pub fn shown(self) -> &'static str {
        match self {
            Self::RegressedLowConfidence => "regressed (low confidence)",
            Self::NoRegressionSeenLowConfidence => "no regression seen (low confidence)",
            v => v.label(),
        }
    }
}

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
    /// The release it first appeared in, when it was judged in a batch of
    /// releases (#1031, D-162); empty otherwise.
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub release: String,
}

/// The numbers of one release in one environment, over the last 90 days.
#[derive(Debug, Clone, Default, Serialize)]
pub struct Side {
    /// Release name.
    pub release: String,
    /// Distinct users (the team's own left out).
    pub users: i64,
    /// Sessions.
    pub sessions: i64,
    /// Sessions with one interaction at most.
    pub bounced: i64,
    /// Sessions with an error.
    pub error_sessions: i64,
    /// Sessions with a completed task.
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
    /// judged and listed first. Empty when not known.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub touched: Vec<String>,
    /// The releases summed in this side when it is a batch of several
    /// (#1031, D-162), oldest first; empty for one release or a period.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub releases: Vec<String>,
    /// The features each release of the batch touched (#576), in
    /// [`Side::releases`] order: what a regression is attributed with.
    #[serde(skip)]
    pub touched_by: Vec<(String, Vec<String>)>,
    /// The features the map says are in beta (#1080, D-172): when only
    /// their success rates got worse, the verdict is low confidence.
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub beta: Vec<String>,
    /// The features the map says are retiring (#1080, D-172): their
    /// success rates are shown, not judged.
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub retiring: Vec<String>,
    /// The answers to the mood check (#1119, D-179): *Not great*, *Okay*,
    /// *Great*; summed over a batch.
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
    /// Share of sessions with a completed task.
    #[must_use]
    pub fn task_rate(&self) -> f64 {
        share(self.task_sessions, self.sessions)
    }
    /// Completed tasks per session: shown, not judged (D-165).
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
            crate::TaskValue::new(self.sessions, self.task_sessions, false)
        }
    }
    /// Enough sessions to test a share.
    fn enough(&self) -> bool {
        self.sessions >= MIN_SESSIONS
    }
    fn vital(&self, name: &str) -> Option<&VitalP75> {
        self.vitals.iter().find(|v| v.name == name)
    }
    fn feature(&self, key: &str) -> Option<&FeatureUse> {
        self.features.iter().find(|f| f.feature == key)
    }

    /// A goal KPI's value on this release, when the release gives one,
    /// and whether it rests on enough measurements.
    fn kpi(&self, kpi: &str) -> Option<(f64, bool)> {
        let vital = |n: &str| self.vital(n).map(|v| (v.p75, v.samples >= MIN_SESSIONS));
        match kpi {
            "error_rate" => Some((self.error_rate(), self.enough())),
            "bounce_rate" => Some((self.bounce_rate(), self.enough())),
            "avg_secs" => Some((self.avg_secs, self.enough())),
            "tasks_per_session" => Some((self.tasks_per_session(), self.enough())),
            "task_completion" => {
                let v = self.value();
                if !v.completion {
                    return None;
                }
                Some((v.rate?, v.started >= MIN_SESSIONS))
            }
            "lcp_p75" => vital("LCP"),
            "inp_p75" => vital("INP"),
            "cls_p75" => vital("CLS"),
            k => {
                let f = self.feature(k.strip_prefix("success:")?)?;
                Some((share(f.succeeded, f.sessions), f.sessions >= MIN_SESSIONS))
            }
        }
    }
}

/// How one number moved.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum Outcome {
    /// Worse than the release before.
    Worse,
    /// Better.
    Better,
    /// No change that counts.
    Same,
    /// Too few measurements on one side to say.
    TooFew,
    /// Shown, not judged.
    Info,
}

/// One number compared.
#[derive(Debug, Clone, Serialize)]
pub struct Check {
    /// `kpi`, `errors`, `vital`, `feature`, `guardrail`, `goal`, `route` or
    /// `runtime`.
    pub kind: &'static str,
    /// The KPI key, vital or feature.
    pub key: String,
    /// As shown.
    pub label: String,
    /// On the release before.
    pub previous: Option<f64>,
    /// On this release.
    pub current: f64,
    /// How it moved.
    pub outcome: Outcome,
    /// Whether a `worse` outcome makes the release regressed.
    pub judged: bool,
    /// In plain words.
    pub note: String,
    /// A slower route's slowest request in this release (#607, D-089),
    /// with its session when known: the structured part of its reason, for
    /// a page to open the replay at that time. Never changes the outcome.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub exemplar: Option<crate::routes::Exemplar>,
    /// The releases a worse check is attributed to, in a batch of several
    /// (#1031, D-162): the release a new error group first appeared in,
    /// the releases that touched the feature or the route's feature, or
    /// every release of the batch. Empty outside a batch.
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub candidates: Vec<String>,
}

/// A release compared with the one before it.
#[derive(Debug, Clone, Serialize)]
pub struct Report {
    /// Solo or normal (#1002, D-160): solo is judged on sessions alone.
    pub audience: crate::audience::Audience,
    /// Release name.
    pub release: String,
    /// Environment.
    pub environment: String,
    /// What it was compared with: the release before it, or, as the
    /// verdicts read from the data judge since #1031 (D-162), the days
    /// before its batch (`the 7 days before`); none when nothing was
    /// there.
    pub previous_release: Option<String>,
    /// The verdict; none until the release has enough traffic or is a day
    /// old.
    pub verdict: Option<Verdict>,
    /// Why, in plain words, the worst first.
    pub reasons: Vec<String>,
    /// Hours since its first event.
    pub age_hours: i64,
    /// Its numbers.
    pub current: Side,
    /// The numbers of the release before.
    pub previous: Option<Side>,
    /// The guardrails recorded for its commit before it shipped (#1089,
    /// D-247), each with its value then: read them first. Shown, never
    /// judged. Filled by `releases.report`.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub armed: Option<crate::impact::Armed>,
    /// Every number compared.
    pub checks: Vec<Check>,
    /// Runtime health shown next to the release before (#610): RSS and its
    /// growth, event-loop delay p99, restarts per day. Absent when the
    /// release sent no runtime stats.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub runtime: Option<crate::runtime::RuntimeShown>,
    /// Outgoing dependencies that fail more or got slower than on the
    /// release before (#608, D-090). Shown, never judged: they are not
    /// checks and never change the verdict. Absent when none did.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub dependencies: Vec<crate::dependencies::DependencyChange>,
    /// The release's notes from the git host (#574, D-093): its merged
    /// pull requests grouped, or why they are not there. Shown, never
    /// judged. Filled by `releases.report`.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub notes: Option<crate::release_git::ReleaseNotes>,
    /// The releases judged together with this one (#1031, D-162): a
    /// release too short to judge alone is joined with the next ones.
    /// Set by the verdicts read from the data.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub batch: Option<Batch>,
    /// The days the batch is compared with (#1031, D-162). Set by the
    /// verdicts read from the data.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub baseline: Option<Baseline>,
    /// The app outcomes behind the features it touched (#1077, D-171),
    /// each with those features. Filled by `releases.report`.
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub app_outcomes: Vec<crate::outcomes::Served>,
}

/// The board's *release regression* rule (#227), shared by the verdict:
/// the newer release has at least 16 sessions, and its share of sessions
/// with an error is more than 1.5 times the older one's and 3 points
/// above it.
#[must_use]
pub fn errors_regressed(new_sessions: i64, new_bad: i64, old_sessions: i64, old_bad: i64) -> bool {
    let (rn, ro) = (share(new_bad, new_sessions), share(old_bad, old_sessions));
    new_sessions >= 2 * MIN_GROUP && rn > ro * 1.5 && rn - ro > 0.03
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

fn pct(r: f64) -> String {
    format!("{:.1}%", r * 100.0)
}

/// A share compared with a two-proportion test: worse when it moved the
/// wrong way by at least `min` and significantly, `sig` saying which
/// p-values are (under [`ALPHA`] for a KPI, under the family's false
/// discovery cutoff for a feature, D-109).
fn share_check(
    key: &str,
    label: &str,
    (c, cn): (f64, i64),
    (p, pn): (f64, i64),
    up: bool,
    min: f64,
    sig: &dyn Fn(f64) -> bool,
) -> Check {
    let outcome = match stats::two_proportions(c, cn, p, pn) {
        None => Outcome::TooFew,
        Some(pv) if sig(pv) && (c - p).abs() >= min => {
            if (c > p) == up {
                Outcome::Better
            } else {
                Outcome::Worse
            }
        }
        Some(_) => Outcome::Same,
    };
    Check {
        exemplar: None,
        candidates: Vec::new(),
        kind: "kpi",
        key: key.to_owned(),
        label: label.to_owned(),
        previous: Some(p),
        current: c,
        outcome,
        judged: true,
        note: format!("{label}: {} → {}", pct(p), pct(c)),
    }
}

fn rating_rank(name: &str, v: f64) -> u8 {
    match vitals::rating(name, v) {
        "good" => 0,
        "needs-improvement" => 1,
        _ => 2,
    }
}

/// Compare `current` with `previous` (the release before it in the same
/// environment), `age_hours` after the release's first event, for a
/// project of `audience` (#1002, D-160). `goals` apply in production only
/// (the caller passes none elsewhere).
#[must_use]
pub fn compare_for(
    audience: crate::audience::Audience,
    environment: &str,
    current: &Side,
    previous: Option<&Side>,
    age_hours: i64,
    goals: &[Goal],
) -> Report {
    let c = current;
    let mut checks = Vec::new();
    if let Some(p) = previous {
        let worse = errors_regressed(c.sessions, c.error_sessions, p.sessions, p.error_sessions);
        let better = stats::two_proportions(c.error_rate(), c.sessions, p.error_rate(), p.sessions)
            .is_some_and(|pv| pv < ALPHA && c.error_rate() < p.error_rate());
        checks.push(Check {
            exemplar: None,
            candidates: Vec::new(),
            kind: "kpi",
            key: "error_rate".into(),
            label: "Sessions with errors".into(),
            previous: Some(p.error_rate()),
            current: c.error_rate(),
            outcome: if worse {
                Outcome::Worse
            } else if better {
                Outcome::Better
            } else if !c.enough() || !p.enough() {
                Outcome::TooFew
            } else {
                Outcome::Same
            },
            judged: true,
            note: format!(
                "Sessions with errors: {} → {}",
                pct(p.error_rate()),
                pct(c.error_rate())
            ),
        });
        checks.push(share_check(
            "bounce_rate",
            "Bounce rate",
            (c.bounce_rate(), c.sessions),
            (p.bounce_rate(), p.sessions),
            false,
            MIN_MOVE,
            &|pv| pv < ALPHA,
        ));
        // The value number (D-165): task completion, else the share of
        // sessions with a completed task.
        let (cv, pv) = (c.value(), p.value());
        let mut value = share_check(
            value_key(&cv),
            cv.label(),
            (cv.rate.unwrap_or(0.0), cv.started),
            (pv.rate.unwrap_or(0.0), pv.started),
            true,
            MIN_MOVE,
            &|pv| pv < ALPHA,
        );
        // A drop that came from beta or retiring features alone (#1080).
        stages::settle(&mut value, c, p);
        checks.push(value);
        // How people feel (#1119, D-179): with floors of its own.
        checks.extend(mood::check(c, p));
        let per_user = |s: &Side| share(s.sessions, s.users);
        checks.push(Check {
            exemplar: None,
            candidates: Vec::new(),
            kind: "kpi",
            key: "sessions_per_user".into(),
            label: "Sessions per user".into(),
            previous: Some(per_user(p)),
            current: per_user(c),
            outcome: Outcome::Info,
            judged: false,
            note: format!(
                "{} sessions by {} users (before: {} by {})",
                c.sessions, c.users, p.sessions, p.users
            ),
        });
        for name in VITALS {
            let (Some(cv), Some(pv)) = (c.vital(name), p.vital(name)) else {
                continue;
            };
            let enough = cv.samples >= MIN_SESSIONS && pv.samples >= MIN_SESSIONS;
            let (rc, rp) = (rating_rank(name, cv.p75), rating_rank(name, pv.p75));
            checks.push(Check {
                exemplar: None,
                candidates: Vec::new(),
                kind: "vital",
                key: name.to_owned(),
                label: format!("{name} p75"),
                previous: Some(pv.p75),
                current: cv.p75,
                outcome: if !enough {
                    Outcome::TooFew
                } else if rc > rp {
                    Outcome::Worse
                } else if rc < rp {
                    Outcome::Better
                } else {
                    Outcome::Same
                },
                judged: true,
                note: format!(
                    "{name} p75: {} → {} ({})",
                    vitals::show(name, pv.p75),
                    vitals::show(name, cv.p75),
                    vitals::rating(name, cv.p75)
                ),
            });
        }
        // The features the release touched lead the comparison (#576).
        let (touched, rest) = feature_checks(c, p);
        checks.extend(rest);
        let mut first = touched;
        first.append(&mut checks);
        checks = first;
        for g in goals {
            goal_checks(g, c, p, &mut checks);
        }
        checks.extend(crate::routes::checks(&c.routes, &p.routes));
        if let (Some(cr), Some(pr)) = (&c.runtime, &p.runtime) {
            checks.push(crate::runtime::check(cr, pr));
        }
    }
    let new_errors: Vec<&NewError> = c
        .new_errors
        .iter()
        .filter(|e| e.users >= solo::new_error_users(audience))
        .collect();
    for e in &new_errors {
        checks.push(Check {
            exemplar: None,
            candidates: Vec::new(),
            kind: "errors",
            key: e.fingerprint.clone(),
            label: "New error".into(),
            previous: None,
            current: e.users as f64,
            outcome: Outcome::Worse,
            judged: true,
            note: format!(
                "New {}error: {} ({} users, {} times)",
                if e.server { "server " } else { "" },
                e.sample,
                e.users,
                e.count
            ),
        });
    }
    batch::attribute(c, &mut checks);
    let (verdict, reasons) = decide(c, previous, age_hours, &checks, audience.is_solo());
    let (verdict, mut reasons) =
        mood::settle(verdict, reasons, &checks, c, previous, audience.is_solo());
    solo::confide(audience, verdict, c, previous, &mut reasons);
    Report {
        audience,
        release: c.release.clone(),
        environment: environment.to_owned(),
        previous_release: previous.map(|p| p.release.clone()),
        verdict,
        reasons,
        age_hours,
        current: c.clone(),
        previous: previous.cloned(),
        armed: None,
        checks,
        runtime: c
            .runtime
            .as_ref()
            .map(|cr| crate::runtime::shown(cr, previous.and_then(|p| p.runtime.as_ref()))),
        dependencies: previous
            .map(|p| crate::dependencies::shown(&c.dependencies, &p.dependencies))
            .unwrap_or_default(),
        notes: None,
        batch: None,
        baseline: None,
        app_outcomes: Vec::new(),
    }
}

/// The features compared on two releases: the success rate of each one
/// with a success event used on both, as `(touched, the rest)`. The
/// features the release touched (#576) are in their order, and one that
/// cannot be compared says so, shown and not judged. The thresholds are
/// the same for every feature.
fn feature_checks(c: &Side, p: &Side) -> (Vec<Check>, Vec<Check>) {
    let rates = |f: &FeatureUse| {
        let pf = p.feature(&f.feature)?;
        Some((
            share(f.succeeded, f.sessions),
            share(pf.succeeded, pf.sessions),
            pf.sessions,
        ))
    };
    // Every feature compared is one test of the family, touched or not
    // (D-109): the more features, the stricter each test.
    let ps: Vec<f64> = c
        .features
        .iter()
        .filter_map(|f| {
            let (rc, rp, pn) = rates(f)?;
            stats::two_proportions(rc, f.sessions, rp, pn)
        })
        .collect();
    let cut = stats::fdr_cutoff(&ps, stats::FDR);
    let one = |f: &FeatureUse, touched: bool| {
        let (rc, rp, pn) = rates(f)?;
        let label = if touched {
            format!("Success rate of {} (changed in this release)", f.feature)
        } else {
            format!("Success rate of {}", f.feature)
        };
        let mut ch = share_check(
            &f.feature,
            &label,
            (rc, f.sessions),
            (rp, pn),
            true,
            MIN_FEATURE_DROP,
            &|pv| stats::discovered(cut, pv),
        );
        ch.kind = "feature";
        stages::mark(c, &mut ch);
        Some(ch)
    };
    let mut out = Vec::new();
    for key in &c.touched {
        match c.feature(key).and_then(|f| one(f, true)) {
            Some(ch) => out.push(ch),
            None => out.push(Check {
                exemplar: None,
                candidates: Vec::new(),
                kind: "feature",
                key: key.clone(),
                label: format!("{key} (changed in this release)"),
                previous: None,
                current: 0.0,
                outcome: Outcome::Info,
                judged: false,
                note: format!(
                    "{key} was changed in this release but cannot be compared: it has no success \
                     event, or no sessions on {} and {}.",
                    p.release, c.release
                ),
            }),
        }
    }
    let rest = c
        .features
        .iter()
        .filter(|f| !c.touched.contains(&f.feature))
        .filter_map(|f| one(f, false))
        .collect();
    (out, rest)
}

/// A goal's guardrails (judged) and its KPI (shown) on two releases.
fn goal_checks(g: &Goal, c: &Side, p: &Side, checks: &mut Vec<Check>) {
    let guard = |gr: &Guardrail, checks: &mut Vec<Check>| {
        let (Some((cv, ce)), Some((pv, pe))) = (c.kpi(&gr.kpi), p.kpi(&gr.kpi)) else {
            return;
        };
        let (label, _, _) = kpi_info(&gr.kpi);
        let outcome = if !ce || !pe {
            Outcome::TooFew
        } else if gr.breached(cv) && !gr.breached(pv) {
            Outcome::Worse
        } else if !gr.breached(cv) && gr.breached(pv) {
            Outcome::Better
        } else {
            Outcome::Same
        };
        checks.push(Check {
            exemplar: None,
            candidates: Vec::new(),
            kind: "guardrail",
            key: gr.kpi.clone(),
            label: label.clone(),
            previous: Some(pv),
            current: cv,
            outcome,
            judged: true,
            note: format!(
                "Guardrail {label}: {pv:.3} → {cv:.3} (limit {:.3})",
                gr.limit
            ),
        });
    };
    for gr in &g.guardrails {
        guard(gr, checks);
    }
    let (Some((cv, ce)), Some((pv, pe))) = (c.kpi(&g.kpi), p.kpi(&g.kpi)) else {
        return;
    };
    let (label, _, _) = kpi_info(&g.kpi);
    let gap = |v: f64| (g.target - v).abs();
    checks.push(Check {
        exemplar: None,
        candidates: Vec::new(),
        kind: "goal",
        key: g.kpi.clone(),
        label: label.clone(),
        previous: Some(pv),
        current: cv,
        outcome: if !ce || !pe {
            Outcome::TooFew
        } else if gap(cv) < gap(pv) {
            Outcome::Better
        } else if gap(cv) > gap(pv) {
            Outcome::Worse
        } else {
            Outcome::Same
        },
        judged: false,
        note: format!("Goal {label}: {pv:.3} → {cv:.3} (target {:.3})", g.target),
    });
}

/// The verdict and its reasons from the checks.
fn decide(
    c: &Side,
    previous: Option<&Side>,
    age_hours: i64,
    checks: &[Check],
    solo: bool,
) -> (Option<Verdict>, Vec<String>) {
    // A solo audience is judged on sessions alone (#1002, D-160).
    let sampled = c.sessions >= MIN_SESSIONS && (solo || c.users >= MIN_USERS);
    // Too few for the tests (#952, D-151): what a handful of sessions can
    // show against the release before.
    let low = previous
        .filter(|p| !sampled || !p.enough())
        .map(|p| low_confidence(c, p))
        .unwrap_or_default();
    if !sampled && age_hours < DUE_HOURS {
        if !low.is_empty() {
            return (
                Some(Verdict::RegressedLowConfidence),
                low_reasons(c, low, solo),
            );
        }
        return (None, vec![solo::waiting(c, age_hours, solo)]);
    }
    let worse: Vec<&Check> = checks
        .iter()
        .filter(|x| x.judged && x.outcome == Outcome::Worse)
        .collect();
    if !worse.is_empty() {
        let mut reasons: Vec<String> = worse.iter().map(|x| x.note.clone()).collect();
        // Only features in beta got worse (#1080, D-172).
        if stages::beta_only(c, &worse) {
            reasons.push(stages::BETA_ONLY.to_owned());
            return (Some(Verdict::RegressedLowConfidence), reasons);
        }
        return (Some(Verdict::Regressed), reasons);
    }
    let Some(p) = previous else {
        return (
            Some(Verdict::Inconclusive),
            vec!["No earlier release in this environment to compare with.".into()],
        );
    };
    if (!sampled || !p.enough()) && c.sessions > 0 {
        if !low.is_empty() {
            return (
                Some(Verdict::RegressedLowConfidence),
                low_reasons(c, low, solo),
            );
        }
        return (
            Some(Verdict::NoRegressionSeenLowConfidence),
            vec![
                format!(
                    "No new error, no Web Vital rated worse and no fewer completed tasks than {}, \
                     on too few sessions to be sure.",
                    p.release
                ),
                few(c, p, solo),
            ],
        );
    }
    if !sampled || !p.enough() {
        return (
            Some(Verdict::Inconclusive),
            vec![format!(
                "Too few users to judge: {} sessions by {} users on {}, {} sessions on {} \
                 ({MIN_SESSIONS} sessions and {MIN_USERS} users needed).",
                c.sessions, c.users, c.release, p.sessions, p.release
            )],
        );
    }
    let mut reasons = vec![format!(
        "Nothing got worse than {}: errors, bounce, tasks, Web Vitals, features and guardrails.",
        p.release
    )];
    reasons.extend(
        checks
            .iter()
            .filter(|x| x.judged && x.outcome == Outcome::Better)
            .map(|x| format!("Better: {}", x.note)),
    );
    (Some(Verdict::Healthy), reasons)
}

#[cfg(test)]
mod tests;
