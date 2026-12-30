//! Feature health (#1062, #1147, D-215): the measures of a feature, each
//! with its sample and how it moved: who uses it, the errors on its pages,
//! where people struggle on it (the frictions of its recorded sessions,
//! D-155), the speed of its pages with the cause of a slow one, what its
//! users said and how they feel (#1120).
//!
//! No verdict: a feature is not *painful* or *broken* here (D-200). What
//! is said is counted, and a quality target of the map (#1078, D-173) is
//! met, missed or not checked, because the owner set that bar. The agent
//! reads the numbers and concludes.
//!
//! This file is pure: the measures in, the facts, the missed targets and
//! the signals out. [`read`] gathers the measures; the command
//! `features.health` runs both.

use serde::Serialize;

use crate::frictions::{self, Group};
use crate::performance::Visits;
use crate::session_digest::Kind;
use crate::shares::words;

pub(crate) mod read;
mod signals;
pub mod targets;
#[cfg(test)]
mod tests;

pub use targets::TargetCheck;

/// Use, errors, speed and feedback are read over this many days.
pub const DAYS: i64 = 30;
/// Frictions are read over this many days: recordings are kept 30 days,
/// and the window before must fit in them too (D-155).
pub const FRICTION_DAYS: i64 = frictions::MAX_DAYS;
/// The pages of a feature listed, most used first.
pub const MAX_PAGES: usize = 8;
/// The friction groups listed.
pub const MAX_GROUPS: usize = 5;
/// The roles listed.
pub const MAX_ROLES: usize = 6;

/// Who used it, last [`DAYS`] days and the [`DAYS`] before.
#[derive(Debug, Clone, Default, PartialEq, Serialize)]
pub struct Use {
    /// Users who used it (identified people, else every visitor, D-191).
    pub users: i64,
    /// The days before.
    pub prev_users: i64,
    /// Users of the app.
    pub active: i64,
    /// The days before.
    pub prev_active: i64,
    /// The share of the app's users who used it, 0 to 1; none without a
    /// user. With anonymous users, of the users of each day: `users` and
    /// `active` are averages in whole people, too rounded to divide (D-322).
    pub share: Option<f64>,
    /// The days before.
    pub prev_share: Option<f64>,
    /// Its events, visitors' included: a feature only visitors use has 0
    /// users and some uses.
    pub uses: i64,
    /// Users who reached its success event, now and before; none
    /// without one declared.
    pub success: Option<(i64, i64)>,
}

/// Its sessions and those with an error on its pages.
#[derive(Debug, Clone, Default, PartialEq, Serialize)]
pub struct Errors {
    /// Sessions that used it.
    pub sessions: i64,
    /// Of those, with an error on its pages (or naming it).
    pub with_errors: i64,
    /// The days before.
    pub prev_sessions: i64,
    /// The days before.
    pub prev_with_errors: i64,
}

impl Errors {
    fn share(&self) -> Option<f64> {
        (self.sessions > 0)
            .then(|| self.with_errors.min(self.sessions) as f64 / self.sessions as f64)
    }

    fn prev_share(&self) -> Option<f64> {
        (self.prev_sessions > 0).then(|| {
            self.prev_with_errors.min(self.prev_sessions) as f64 / self.prev_sessions as f64
        })
    }
}

/// Its tasks (D-165): the sessions that used it and those that reached
/// its success event, last [`DAYS`] days and the [`DAYS`] before.
#[derive(Debug, Clone, Default, PartialEq, Serialize)]
pub struct Completion {
    /// Sessions that used it.
    pub sessions: i64,
    /// Of those, sessions that reached its success event.
    pub completed: i64,
    /// The days before.
    pub prev_sessions: i64,
    /// The days before.
    pub prev_completed: i64,
}

/// Where people struggle on it, from its recorded sessions.
#[derive(Debug, Clone, Default, Serialize)]
pub struct Struggle {
    /// Recorded sessions that saw it (its pages, or a moment naming it).
    pub seen: usize,
    /// Of those, with a friction other than a long pause.
    pub touched: usize,
    /// The same, in the window before.
    pub touched_before: usize,
    /// The frictions of `touched` per kind, most first.
    #[serde(skip)]
    pub kinds: Vec<(Kind, usize)>,
    /// Its groups, ranked (D-155), all of them: the answer keeps
    /// [`MAX_GROUPS`].
    pub groups: Vec<Group>,
    /// What the groups were computed over, in words.
    pub note: String,
}

/// Why a page is slow, when the measurements say.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct SlowCause {
    /// The part of the load that weighs most in its slow measurements:
    /// `server`, `connection`, `redirects`, `first_byte`, `load`, `heavy`,
    /// `render` or `unknown`.
    pub cause: &'static str,
    /// In a few words: the speed signal's line.
    pub short: &'static str,
    /// In a sentence: the page's row.
    pub sentence: String,
    /// That part's share of the load time of those measurements, 0-1 (the
    /// whole first byte for its three parts), when they were sent.
    pub share: Option<f64>,
    /// The mean time that part took in those measurements, ms: 1,300 of the
    /// 2,900 in `load_ms`.
    pub part_ms: Option<f64>,
    /// The mean load time of those measurements, ms.
    pub load_ms: Option<f64>,
    /// The slow measurements that carried the parts.
    pub samples: i64,
}

/// One page of the feature.
#[derive(Debug, Clone, Default, Serialize)]
pub struct PageHealth {
    /// Its route: `/orders/:id` for every order.
    pub path: String,
    /// Events of the feature on it, last [`DAYS`] days.
    pub events: i64,
    /// Main content shown (LCP), p75 in ms, when measured.
    pub p75: Option<f64>,
    /// Measurements behind it.
    pub samples: i64,
    /// good / needs-improvement / poor (the public Web Vitals ratings,
    /// whatever the sample: read `samples`), `not measured` or
    /// [`NOT_READ`].
    pub rating: &'static str,
    /// Why it is slow, when it is and the measurements say.
    pub cause: Option<SlowCause>,
    /// Response to a click (INP), p75 in ms, when measured (#1078).
    pub inp_p75: Option<f64>,
    /// Measurements behind it.
    pub inp_samples: i64,
    /// The visits that sent a measure on it, and those that did well there:
    /// Performance as on Home (D-374), last [`DAYS`] days. No share without
    /// such a visit; none at all when it could not be read.
    pub performance: Option<Visits>,
    /// Friction groups on it (errors left out), last [`FRICTION_DAYS`].
    pub frictions: usize,
    /// Error and failed-request groups on it, same window.
    pub errors: usize,
}

/// A page's rating when its speed could not be read.
pub const NOT_READ: &str = "not read";

/// A measure that could not be read right now (#1062): it is said under
/// *Not checked*, never read as fine or zero.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum Unread {
    /// Who used it and the app.
    Adoption,
    /// The sessions with an error on its pages.
    Errors,
    /// Its pages: their errors and their speed are then not known either,
    /// and frictions count what names it only.
    Pages,
    /// The speed of its pages.
    Speed,
    /// The visits that did well on its pages.
    Performance,
    /// Its use per role.
    Roles,
    /// Its tasks: the sessions that reached its success event.
    Completion,
}

impl Unread {
    /// What could not be checked, in a sentence.
    #[must_use]
    pub fn sentence(self) -> &'static str {
        match self {
            Self::Adoption => "Used by: who used it could not be read right now.",
            Self::Errors => "Errors: the sessions with an error could not be read right now.",
            Self::Pages => {
                "Its pages: they could not be read right now, so their errors and their speed \
                 are not known, and frictions count only what names the feature."
            }
            Self::Speed => "Speed: the speed of its pages could not be read right now.",
            Self::Performance => {
                "Performance: the visits that did well on its pages could not be read right now."
            }
            Self::Roles => "Who uses it: its use per role could not be read right now.",
            Self::Completion => {
                "Finished: the sessions that completed its task could not be read right now."
            }
        }
    }
}

/// One role's use of it.
#[derive(Debug, Clone, Default, PartialEq, Serialize)]
pub struct RoleUse {
    /// The role, as the map names it.
    pub role: String,
    /// People of the role who used it.
    pub users: i64,
    /// People of the role who used the app.
    pub active: i64,
    /// The share of them who used it, as [`Use::share`].
    pub share: Option<f64>,
}

/// What its users said.
#[derive(Debug, Clone, Default, PartialEq, Serialize)]
pub struct Said {
    /// Feedbacks.
    pub total: i64,
    /// The texts beside them: after a *Not great* answer, what agents
    /// recorded, and the free answers to surveys.
    pub texts: i64,
    /// Feedbacks with a rating.
    pub rated: i64,
    /// Their mean rating.
    pub mean: Option<f64>,
    /// The latest text, for a caller allowed to read it (an admin).
    #[serde(skip_serializing_if = "Option::is_none")]
    pub latest: Option<String>,
}

/// What the answer is made of. `None`: that signal could not be read.
#[derive(Debug, Clone, Default)]
pub struct Measures {
    /// Adoption.
    pub use_: Use,
    /// Errors on its pages.
    pub errors: Errors,
    /// Frictions, none when the recordings could not be read.
    pub struggle: Option<Struggle>,
    /// Its pages, most used first.
    pub pages: Vec<PageHealth>,
    /// LCP p75 over all its pages and its measurements.
    pub speed: Option<(f64, i64)>,
    /// Performance over all its pages (D-374): a visit counts once; none when
    /// it could not be read.
    pub performance: Option<Visits>,
    /// Feedback, none when it could not be read.
    pub said: Option<Said>,
    /// Use per role.
    pub roles: Vec<RoleUse>,
    /// What could not be read; its measure above is then empty.
    pub unread: Vec<Unread>,
    /// The map says it is retiring (#1080, D-172): said with its use.
    pub retiring: bool,
    /// Its tasks, with a success event declared and read.
    pub completion: Option<Completion>,
    /// Its quality targets in the map (#1078, D-173).
    pub targets: openlens_featuremap::Targets,
    /// How people feel on its pages (#1120), last [`DAYS`] days against
    /// the [`DAYS`] before; none when its pages never asked or it could
    /// not be read.
    pub mood: Option<crate::mood_score::MoodScore>,
    /// What becomes of its AI answers (#1101), last [`DAYS`] days; none
    /// without an `$ai_outcome`. It never weighs in the verdict.
    pub ai: Option<crate::ai_outcomes::AiFeature>,
}

impl Measures {
    /// Whether `x` could not be read. The errors and the speed are those of
    /// its pages: without the pages, a count of 0 is not known to be 0.
    fn lost(&self, x: Unread) -> bool {
        self.unread.contains(&x)
            || matches!(x, Unread::Errors | Unread::Speed) && self.unread.contains(&Unread::Pages)
    }
}

/// One of the signals, ready to print: a tile.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct Signal {
    /// What it is: Used by, Sessions with errors, Struggle, Speed, Feedback.
    pub label: &'static str,
    /// The figure, or `—`.
    pub value: String,
    /// How it moved, or its rating, in a few words.
    pub change: String,
    /// One line of context.
    pub detail: String,
    /// `good` or `bad` when a target of the map is met or missed, or when
    /// the public Web Vitals ratings say so (`warn` between); else
    /// `muted`: OpenLens does not judge the number.
    pub tone: &'static str,
}

/// A feature's health.
#[derive(Debug, Clone, Serialize)]
pub struct FeatureHealth {
    /// Its key.
    pub feature: String,
    /// Its name.
    pub name: String,
    /// The environment read.
    pub environment: String,
    /// One sentence: who uses it, and how it does against its targets.
    pub summary: String,
    /// The targets of the map it misses, each with its value and sample.
    pub missed: Vec<String>,
    /// What was measured, in sentences, each with its sample and window.
    pub facts: Vec<String>,
    /// What could not be checked, and why.
    pub unchecked: Vec<String>,
    /// The measures that could not be read right now.
    pub unread: Vec<Unread>,
    /// Adoption, errors, struggle, speed, feedback; then how people feel
    /// on its pages when they asked (#1120).
    pub signals: Vec<Signal>,
    /// Where people struggle on it, ranked, with example sessions.
    pub frictions: Vec<Group>,
    /// What the frictions were computed over; none when unavailable.
    pub frictions_note: Option<String>,
    /// Its most used pages, the slowest first (LCP p75), then those that are
    /// not measured.
    pub pages: Vec<PageHealth>,
    /// Use per role, most users first.
    pub roles: Vec<RoleUse>,
    /// The adoption, errors, frictions, speed and feedback measured.
    pub measures: MeasuresOut,
    /// Its quality targets, each met, missed or unchecked (#1078, D-173).
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub targets: Vec<TargetCheck>,
    /// The targets its last [`DAYS`] days support, each stricter than the
    /// one it has: what an agent may propose to write into the map.
    #[serde(skip_serializing_if = "openlens_featuremap::Targets::is_empty")]
    pub target_drafts: openlens_featuremap::Targets,
    /// The windows, in words.
    pub note: String,
}

/// [`Measures`] as answered (the pages, roles and groups are above).
#[derive(Debug, Clone, Serialize)]
pub struct MeasuresOut {
    /// Adoption.
    #[serde(rename = "use")]
    pub use_: Use,
    /// Errors on its pages.
    pub errors: Errors,
    /// Recorded sessions that saw it, struggled, struggled before.
    pub struggle: Option<(usize, usize, usize)>,
    /// LCP p75 over its pages and its measurements.
    pub speed: Option<(f64, i64)>,
    /// Performance over its pages (D-374): the visits that sent a measure on
    /// one of them, and those that did well on all of them.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub performance: Option<Visits>,
    /// Feedback.
    pub feedback: Option<Said>,
    /// Its tasks, with a success event declared.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub completion: Option<Completion>,
    /// How people feel on its pages (#1120); absent when they never asked.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub mood: Option<crate::mood_score::MoodScore>,
    /// What becomes of its AI answers (#1101); absent when it has none.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub ai: Option<crate::ai_outcomes::AiFeature>,
}

/// A page's slowness in words, from the dominant part of its slow LCP
/// measurements (`phase`: a [`crate::vital_parts::PHASES`] key) and, when
/// it is the first byte, the part its slow first bytes spend most on
/// (`ttfb`: a [`crate::ttfb`] part and the median server time, ms). The
/// caller adds the share and the sample.
#[must_use]
pub fn slow_cause(
    phase: Option<&str>,
    ttfb: Option<(&'static str, Option<f64>)>,
    first_byte_ms: Option<f64>,
) -> SlowCause {
    let ms = |v: f64| crate::vitals::show("LCP", v);
    let (cause, short, sentence) = match (phase, ttfb) {
        (Some("ttfb"), Some(("server", server))) => (
            "server",
            "Server answers slowly",
            server.map_or_else(
                || "Slow because the server answers slowly".to_owned(),
                |s| format!("Slow because the server takes {} to answer", ms(s)),
            ),
        ),
        (Some("ttfb"), Some(("connection", _))) => (
            "connection",
            "Slow connection setup",
            "Slow because setting up the connection takes long".to_owned(),
        ),
        (Some("ttfb"), Some(("redirects", _))) => (
            "redirects",
            "Redirects before the page",
            "Slow because of redirects before the page loads".to_owned(),
        ),
        (Some("ttfb"), _) => (
            "first_byte",
            "The first byte arrives late",
            first_byte_ms.map_or_else(
                || "Slow because the first byte arrives late".to_owned(),
                |v| format!("Slow because the first byte takes {} to arrive", ms(v)),
            ),
        ),
        (Some("load_delay"), _) => (
            "load",
            "Main content starts late",
            "Slow because its main image or text starts loading late".to_owned(),
        ),
        (Some("load_time"), _) => (
            "heavy",
            "Main content is heavy",
            "Slow because its main image or file is heavy to download".to_owned(),
        ),
        (Some("render_delay"), _) => (
            "render",
            "The page draws late",
            "Slow because the page waits before drawing its main content".to_owned(),
        ),
        _ => (
            "unknown",
            "Cause not measured yet",
            "Slow; the cause is not measured yet (a browser SDK without the parts)".to_owned(),
        ),
    };
    SlowCause {
        cause,
        short,
        sentence,
        share: None,
        part_ms: None,
        load_ms: None,
        samples: 0,
    }
}

/// `pages`, the slowest first; those not measured last, as they come.
fn slowest_first(mut pages: Vec<PageHealth>) -> Vec<PageHealth> {
    pages.sort_by(|a, b| match (a.p75, b.p75) {
        (Some(a), Some(b)) => b.total_cmp(&a),
        (a, b) => b.is_some().cmp(&a.is_some()),
    });
    pages
}

/// The public rating of an LCP p75, whatever its sample.
#[must_use]
pub fn rate(p75: Option<f64>) -> &'static str {
    p75.map_or("not measured", |v| crate::vitals::rating("LCP", v))
}

/// What a group is, in a few words: "Dead clicks on “Continue”".
#[must_use]
pub fn group_words(g: &Group) -> String {
    match &g.element {
        Some(e) if !e.is_empty() => format!("{} on “{e}”", frictions::word(g.kind)),
        _ => frictions::word(g.kind).to_owned(),
    }
}

/// `n` with `one` or `many`: "1 person", "12 people".
fn count(n: i64, one: &str, many: &str) -> String {
    format!("{n} {}", if n == 1 { one } else { many })
}

/// Who uses it, in one sentence without its full stop.
fn adoption(m: &Measures) -> String {
    let u = &m.use_;
    let retiring = if m.retiring {
        "; the map says it is retiring"
    } else {
        ""
    };
    if u.users == 0 {
        // Uses without a user are visitors' (#1167).
        let who = if u.uses > 0 {
            "Only visitors who are not logged in"
        } else {
            "Nobody"
        };
        return format!("{who} used it in the last {DAYS} days{retiring}");
    }
    let share = u
        .share
        .map_or_else(String::new, |s| format!(" ({})", words(s)));
    format!(
        "{} of {} used it in the last {DAYS} days{share}{retiring}",
        u.users,
        count(u.active, "active person", "active people")
    )
}

/// How it does against its targets, to end the summary; empty without one.
fn against_targets(checks: &[TargetCheck]) -> String {
    let n = checks.len();
    let of = |state: &str| checks.iter().filter(|c| c.state == state).count();
    let (met, missed) = (of(targets::MET), of(targets::MISSED));
    let words = match (n, met, missed) {
        (0, _, _) => return String::new(),
        (1, 1, _) => "it meets its target".to_owned(),
        (1, _, 1) => "it misses its target".to_owned(),
        (1, _, _) => "its target could not be checked".to_owned(),
        _ => {
            let mut parts = vec![format!("{met} of its {n} targets met")];
            if missed > 0 {
                parts.push(format!("{missed} missed"));
            }
            if n > met + missed {
                parts.push(format!("{} not checked", n - met - missed));
            }
            parts.join(", ")
        }
    };
    format!("; {words}")
}

/// What was measured, in sentences: its success event, the errors on its
/// pages, its first friction, its slowest page and its ratings.
fn facts(m: &Measures) -> Vec<String> {
    let lost = |x: Unread| m.lost(x);
    let mut out = Vec::new();
    if let Some((now, before)) = m.use_.success.filter(|_| !lost(Unread::Adoption)) {
        out.push(format!(
            "{} reached its success event in the last {DAYS} days, {before} in the {DAYS} days before.",
            count(now, "person", "people")
        ));
    }
    if let Some(s) = m.errors.share().filter(|_| !lost(Unread::Errors)) {
        let before = m.errors.prev_share().map_or_else(String::new, |p| {
            format!("; {} in the {DAYS} days before", words(p))
        });
        out.push(format!(
            "{} of the sessions that used it hit an error on its pages ({} of {}, last {DAYS} days{before}).",
            words(s),
            m.errors.with_errors.min(m.errors.sessions),
            m.errors.sessions
        ));
    }
    if let Some(g) = m.struggle.as_ref().and_then(|s| s.groups.first()) {
        let page = g.page.as_deref().unwrap_or(frictions::BEFORE_FIRST_PAGE);
        out.push(format!(
            "{} on {page}: {} recorded, {} of the page's (last {FRICTION_DAYS} days).",
            group_words(g),
            count(
                i64::try_from(g.sessions).unwrap_or(i64::MAX),
                "session",
                "sessions"
            ),
            words(g.share)
        ));
    }
    let slowest = m
        .pages
        .iter()
        .filter_map(|p| Some((p, p.p75?)))
        .max_by(|a, b| a.1.total_cmp(&b.1));
    if let Some((p, v)) = slowest {
        let why = p
            .cause
            .as_ref()
            .map_or_else(String::new, |c| format!(". {}", c.sentence));
        out.push(format!(
            "On {}, one visit in four waits {} or more for the main content ({}, last {DAYS} days){why}.",
            p.path,
            crate::vitals::show("LCP", v),
            count(p.samples, "measurement", "measurements")
        ));
    }
    if let Some((mean, n)) = m.said.as_ref().and_then(|s| Some((s.mean?, s.rated))) {
        out.push(format!(
            "Users rate it {mean:.1} out of 5 ({}, last {DAYS} days).",
            count(n, "rating", "ratings")
        ));
    }
    out
}

/// The answer for `name` (`key`) from `m`, read in `environment`.
#[must_use]
pub fn describe(key: &str, name: &str, environment: &str, m: Measures) -> FeatureHealth {
    let lost = |x: Unread| m.lost(x);
    let checks = targets::checks(&m);
    let missed: Vec<String> = checks.iter().filter_map(targets::missed).collect();

    // What could not be checked, said rather than read as fine.
    let mut unchecked: Vec<String> = m.unread.iter().map(|x| x.sentence().to_owned()).collect();
    match &m.struggle {
        None => unchecked.push("Struggle: the recordings could not be read.".to_owned()),
        Some(s) if s.seen == 0 => unchecked.push(format!(
            "Struggle: no recorded session saw it in the last {FRICTION_DAYS} days."
        )),
        Some(_) => {}
    }
    if !lost(Unread::Speed) && m.speed.is_none() {
        unchecked.push(format!(
            "Speed: no page speed measured on its pages in the last {DAYS} days."
        ));
    }
    if m.targets.rating.is_none() {
        match &m.said {
            None => unchecked.push("Feedback: it could not be read right now.".to_owned()),
            Some(s) if s.rated == 0 => {
                unchecked.push(format!("Feedback: no rating in the last {DAYS} days."));
            }
            Some(_) => {}
        }
    }
    for c in checks.iter().filter(|c| c.state == targets::UNCHECKED) {
        if let Some(why) = &c.why {
            unchecked.push(format!(
                "{} target ({}): {why}.",
                c.label,
                targets::show_target(c.measure, c.target)
            ));
        }
    }

    let summary = if lost(Unread::Adoption) {
        format!(
            "Who used it could not be read right now{}.",
            against_targets(&checks)
        )
    } else {
        format!("{}{}.", adoption(&m), against_targets(&checks))
    };
    let facts = facts(&m);
    let signals = signals::signals(&m, &checks);
    let target_drafts = targets::draft(&m);
    let (frictions, frictions_note, struggle) = match m.struggle {
        Some(s) => (
            s.groups.into_iter().take(MAX_GROUPS).collect(),
            Some(s.note),
            Some((s.seen, s.touched, s.touched_before)),
        ),
        None => (Vec::new(), None, None),
    };
    FeatureHealth {
        feature: key.to_owned(),
        name: name.to_owned(),
        environment: environment.to_owned(),
        summary,
        missed,
        facts,
        unchecked,
        unread: m.unread,
        signals,
        frictions,
        frictions_note,
        pages: slowest_first(m.pages),
        roles: m.roles,
        measures: MeasuresOut {
            use_: m.use_,
            errors: m.errors,
            struggle,
            speed: m.speed,
            performance: m.performance,
            feedback: m.said,
            completion: m.completion,
            mood: m.mood,
            ai: m.ai,
        },
        targets: checks,
        target_drafts,
        note: format!(
            "Use, errors, speed and feedback: last {DAYS} days, against the {DAYS} before. \
             Struggle: last {FRICTION_DAYS} days, from recorded sessions."
        ),
    }
}
