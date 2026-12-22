//! Feature health (#1062, D-169): one verdict in words for a feature,
//! from its adoption, the errors on its pages, where people struggle on it
//! (the frictions of its recorded sessions, D-155), the speed of its pages
//! and what its users said. Slowness is explained by its cause.
//!
//! This file is pure: the measures in, the verdict, its reasons and the
//! five signals out. [`read`] gathers the measures; the command
//! `features.health` runs both.
//!
//! Fixed rules (D-014), in this order, the first that holds wins:
//!
//! 1. **Not enough data**: fewer than [`MIN_ACTIVE`] people used the app
//!    in the last 30 days (a solo audience proves nothing);
//! 2. **Unused**: nobody used the feature in the last 30 days;
//! 3. **Not enough data**: fewer than [`MIN_USERS`] people used it;
//! 4. **Broken**: its success event stopped (at least [`MIN_USERS`] people
//!    reached it in the 30 days before, none now), or at least
//!    [`BROKEN_ERRORS`] of its sessions hit an error on its pages (from
//!    [`MIN_SESSIONS`] sessions). A feature the map says is retiring is
//!    not broken because its success stopped (#1080, D-172);
//! 5. **Used but painful**: any one of at least [`PAINFUL_ERRORS`] of its
//!    sessions with an error on its pages (from [`MIN_SESSIONS`]); a
//!    friction touching at least [`frictions::CARD_SESSIONS`] recorded
//!    sessions and [`frictions::CARD_SHARE`] of its page's; a page whose
//!    main content shows *poor* (LCP p75, from
//!    [`crate::insights::MIN_GROUP`] measurements); a mean rating under
//!    [`PAINFUL_RATING`] from [`MIN_RATINGS`] ratings;
//! 6. **Healthy** otherwise, saying which signals could not be checked.

use serde::Serialize;

use crate::frictions::{self, Group};
use crate::session_digest::Kind;

pub(crate) mod read;
#[cfg(test)]
mod tests;

/// Use, errors, speed and feedback are read over this many days.
pub const DAYS: i64 = 30;
/// Frictions are read over this many days: recordings are kept 30 days,
/// and the window before must fit in them too (D-155).
pub const FRICTION_DAYS: i64 = frictions::MAX_DAYS;
/// Fewer people than this used the app: not enough data.
pub const MIN_ACTIVE: i64 = 3;
/// Fewer people than this used the feature: not enough data.
pub const MIN_USERS: i64 = 3;
/// The error rules need this many sessions that used it.
pub const MIN_SESSIONS: i64 = 10;
/// From this share of its sessions with an error on its pages: broken.
pub const BROKEN_ERRORS: f64 = 0.5;
/// From this share: used but painful.
pub const PAINFUL_ERRORS: f64 = 0.05;
/// A mean rating under this is painful...
pub const PAINFUL_RATING: f64 = 3.0;
/// ... from this many ratings.
pub const MIN_RATINGS: i64 = 5;
/// The pages of a feature listed, most used first.
pub const MAX_PAGES: usize = 8;
/// The friction groups listed.
pub const MAX_GROUPS: usize = 5;
/// The roles listed.
pub const MAX_ROLES: usize = 6;

/// The verdict.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum Verdict {
    /// Too few people to judge.
    NotEnoughData,
    /// Nobody used it.
    Unused,
    /// Its success stopped, or most of its sessions hit an error.
    Broken,
    /// Used, but errors, frictions, a slow page or poor ratings hurt.
    #[serde(rename = "used_but_painful")]
    Painful,
    /// Nothing stands out.
    Healthy,
}

impl Verdict {
    /// In words.
    #[must_use]
    pub const fn label(self) -> &'static str {
        match self {
            Self::NotEnoughData => "Not enough data",
            Self::Unused => "Unused",
            Self::Broken => "Broken",
            Self::Painful => "Used but painful",
            Self::Healthy => "Healthy",
        }
    }

    /// Its tone: `good`, `warn`, `bad` or `muted`.
    #[must_use]
    pub const fn tone(self) -> &'static str {
        match self {
            Self::NotEnoughData | Self::Unused => "muted",
            Self::Broken => "bad",
            Self::Painful => "warn",
            Self::Healthy => "good",
        }
    }
}

/// Who used it, last [`DAYS`] days and the [`DAYS`] before.
#[derive(Debug, Clone, Default, PartialEq, Serialize)]
pub struct Use {
    /// People who used it.
    pub users: i64,
    /// The days before.
    pub prev_users: i64,
    /// People who used the app.
    pub active: i64,
    /// The days before.
    pub prev_active: i64,
    /// People who reached its success event, now and before; none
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
    /// Its groups, ranked (D-155), all of them: the verdict reads each,
    /// the answer keeps [`MAX_GROUPS`].
    pub groups: Vec<Group>,
    /// What the groups were computed over, in words.
    pub note: String,
}

/// Why a page is slow, when the measurements say.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct SlowCause {
    /// `server`, `network`, `connection`, `redirects`, `first_byte`,
    /// `load`, `heavy`, `render` or `unknown`.
    pub cause: &'static str,
    /// In a few words: the speed signal's line.
    pub short: &'static str,
    /// In a sentence: the page's row.
    pub sentence: String,
}

/// One page of the feature.
#[derive(Debug, Clone, Default, Serialize)]
pub struct PageHealth {
    /// Its path.
    pub path: String,
    /// Events of the feature on it, last [`DAYS`] days.
    pub events: i64,
    /// Main content shown (LCP), p75 in ms, when measured.
    pub p75: Option<f64>,
    /// Measurements behind it.
    pub samples: i64,
    /// good / needs-improvement / poor, `too_few`, `not measured` or
    /// [`NOT_READ`].
    pub rating: &'static str,
    /// Why it is slow, when it is and the measurements say.
    pub cause: Option<SlowCause>,
    /// Friction groups on it (errors left out), last [`FRICTION_DAYS`].
    pub frictions: usize,
    /// Error and failed-request groups on it, same window.
    pub errors: usize,
}

/// A page's rating when its speed could not be read.
pub const NOT_READ: &str = "not read";

/// A measure that could not be read right now (#1062): the others still
/// judge, and it is said under *Not checked*, never read as fine or zero.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum Unread {
    /// Who used it and the app: no verdict without it.
    Adoption,
    /// The sessions with an error on its pages.
    Errors,
    /// Its pages: errors and frictions then count what names it only.
    Pages,
    /// The speed of its pages.
    Speed,
    /// Its use per role.
    Roles,
}

impl Unread {
    /// What could not be checked, in a sentence.
    #[must_use]
    pub fn sentence(self) -> &'static str {
        match self {
            Self::Adoption => "Used by: who used it could not be read right now.",
            Self::Errors => "Errors: the sessions with an error could not be read right now.",
            Self::Pages => {
                "Its pages: they could not be read right now, so errors and frictions count \
                 only what names the feature."
            }
            Self::Speed => "Speed: the speed of its pages could not be read right now.",
            Self::Roles => "Who uses it: its use per role could not be read right now.",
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
}

/// What its users said.
#[derive(Debug, Clone, Default, PartialEq, Serialize)]
pub struct Said {
    /// Feedbacks.
    pub total: i64,
    /// Feedbacks with a rating.
    pub rated: i64,
    /// Their mean rating.
    pub mean: Option<f64>,
    /// The latest text, for a caller allowed to read it (an admin).
    #[serde(skip_serializing_if = "Option::is_none")]
    pub latest: Option<String>,
}

/// What the verdict is made of. `None`: that signal could not be read.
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
    /// Feedback, none when it could not be read.
    pub said: Option<Said>,
    /// Use per role.
    pub roles: Vec<RoleUse>,
    /// What could not be read; its measure above is then empty.
    pub unread: Vec<Unread>,
    /// The map says it is retiring (#1080, D-172): its success event
    /// stopping is not a break, and a fall in use is not a warning.
    pub retiring: bool,
}

/// One of the five signals, ready to print: a tile.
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
    /// `good`, `warn`, `bad` or `muted`.
    pub tone: &'static str,
    /// It weighs in the verdict.
    pub counts: bool,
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
    /// The verdict.
    pub verdict: Verdict,
    /// In words.
    pub label: &'static str,
    /// Its tone.
    pub tone: &'static str,
    /// One sentence: why.
    pub summary: String,
    /// Each rule that holds, with its window.
    pub reasons: Vec<String>,
    /// The signals that could not be checked, and why.
    pub unchecked: Vec<String>,
    /// The measures that could not be read right now.
    pub unread: Vec<Unread>,
    /// Adoption, errors, struggle, speed, feedback.
    pub signals: Vec<Signal>,
    /// Where people struggle on it, ranked, with example sessions.
    pub frictions: Vec<Group>,
    /// What the frictions were computed over; none when unavailable.
    pub frictions_note: Option<String>,
    /// Its pages, most used first.
    pub pages: Vec<PageHealth>,
    /// Use per role, most users first.
    pub roles: Vec<RoleUse>,
    /// The adoption, errors, frictions, speed and feedback measured.
    pub measures: MeasuresOut,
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
    /// Feedback.
    pub feedback: Option<Said>,
}

/// `x` as a whole percentage.
fn pct(x: f64) -> String {
    format!("{:.0}%", x * 100.0)
}

/// `x` as a percentage, with a decimal under 10 %.
fn pct1(x: f64) -> String {
    if x > 0.0 && x < 0.1 {
        format!("{:.1}%", x * 100.0)
    } else {
        pct(x)
    }
}

/// "one session in three" for shares between a tenth and a half.
fn one_in(share: f64) -> Option<String> {
    const WORDS: [&str; 9] = [
        "two", "three", "four", "five", "six", "seven", "eight", "nine", "ten",
    ];
    if !(0.095..=0.5).contains(&share) {
        return None;
    }
    let n = (1.0 / share).round() as usize;
    WORDS
        .get(n.checked_sub(2)?)
        .map(|w| format!("one session in {w}"))
}

/// A page's slowness in words, from the dominant part of its slow LCP
/// measurements (`phase`: a [`crate::vital_parts::PHASES`] key) and, when
/// it is the first byte, the cause of its slow first bytes (`ttfb`: a
/// [`crate::ttfb`] cause and the median server time, ms).
#[must_use]
pub fn slow_cause(
    phase: Option<&str>,
    ttfb: Option<(&'static str, Option<f64>)>,
    first_byte_ms: Option<f64>,
) -> SlowCause {
    let ms = |v: f64| crate::vitals::show("LCP", v);
    let (cause, short, sentence) = match (phase, ttfb) {
        (Some("ttfb"), Some(("server" | "app" | "proxy", server))) => (
            "server",
            "Server answers slowly",
            server.map_or_else(
                || "Slow because the server answers slowly".to_owned(),
                |s| format!("Slow because the server takes {} to answer", ms(s)),
            ),
        ),
        (Some("ttfb"), Some(("network", _))) => (
            "network",
            "Slow visitor networks",
            "Slow because visitors' networks are slow".to_owned(),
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
    }
}

/// The rating of an LCP p75 from `samples` measurements.
#[must_use]
pub fn rate(p75: Option<f64>, samples: i64) -> &'static str {
    match p75 {
        None => "not measured",
        Some(_) if samples < crate::insights::MIN_GROUP => crate::vitals::TOO_FEW,
        Some(v) => crate::vitals::rating("LCP", v),
    }
}

/// The first group that makes it painful, if any.
fn painful_group(groups: &[Group]) -> Option<&Group> {
    groups.iter().find(|g| {
        g.kind != Kind::Idle
            && g.sessions >= frictions::CARD_SESSIONS
            && g.share >= frictions::CARD_SHARE
    })
}

/// What a group is, in a few words: "Dead clicks on “Continue”".
#[must_use]
pub fn group_words(g: &Group) -> String {
    match &g.element {
        Some(e) if !e.is_empty() => format!("{} on “{e}”", frictions::word(g.kind)),
        _ => frictions::word(g.kind).to_owned(),
    }
}

/// The adoption phrase that opens the summary.
fn adoption(u: &Use) -> String {
    let share = (u.active > 0).then(|| u.users as f64 / u.active as f64);
    match share {
        Some(s) if s >= 0.5 => "Most people use it".to_owned(),
        Some(s) => format!("Used by {} of active users", pct(s)),
        None => format!("Used by {} people", u.users),
    }
}

/// `s` with its first letter in capitals.
fn capital(s: &str) -> String {
    let mut c = s.chars();
    c.next()
        .map_or_else(String::new, |f| f.to_uppercase().chain(c).collect())
}

/// The groups listed: the first [`MAX_GROUPS`], and the one that makes
/// it painful in the last place when it ranks below them.
fn shown(mut groups: Vec<Group>) -> Vec<Group> {
    let at = groups
        .iter()
        .position(|g| painful_group(std::slice::from_ref(g)).is_some());
    if let Some(i) = at.filter(|i| *i >= MAX_GROUPS) {
        groups.swap(MAX_GROUPS - 1, i);
    }
    groups.truncate(MAX_GROUPS);
    groups
}

/// Judge `name` (`key`) from `m`, read in `environment`.
#[must_use]
pub fn judge(key: &str, name: &str, environment: &str, m: Measures) -> FeatureHealth {
    let u = &m.use_;
    let mut reasons: Vec<String> = Vec::new();
    // The few words of each reason, for the summary.
    let mut short: Vec<String> = Vec::new();
    let mut unchecked: Vec<String> = Vec::new();

    let lost = |x: Unread| m.unread.contains(&x);
    let no_errors = lost(Unread::Errors);
    let err_share = m
        .errors
        .share()
        .filter(|_| m.errors.sessions >= MIN_SESSIONS && !no_errors);
    if !no_errors && m.errors.sessions > 0 && m.errors.sessions < MIN_SESSIONS {
        unchecked.push(format!(
            "Errors: only {} sessions used it, {MIN_SESSIONS} are needed.",
            m.errors.sessions
        ));
    }
    let stopped = u
        .success
        .filter(|(now, before)| !m.retiring && *now == 0 && *before >= MIN_USERS);
    let slow_page = m.pages.iter().find(|p| p.rating == "poor");
    let group = m.struggle.as_ref().and_then(|s| painful_group(&s.groups));
    let rated = m
        .said
        .as_ref()
        .filter(|s| s.rated >= MIN_RATINGS)
        .and_then(|s| s.mean.map(|mean| (mean, s.rated)));

    let verdict = if lost(Unread::Adoption) {
        reasons.push(
            "Who used it could not be read right now: no verdict without it. Reload in a moment."
                .to_owned(),
        );
        Verdict::NotEnoughData
    } else if u.active < MIN_ACTIVE {
        reasons.push(format!(
            "Only {} people used the app in the last {DAYS} days: too few to judge.",
            u.active
        ));
        Verdict::NotEnoughData
    } else if u.users == 0 {
        reasons.push(format!(
            "Nobody used it in the last {DAYS} days{}.",
            if m.retiring {
                ", as expected: it is retiring"
            } else {
                ""
            }
        ));
        Verdict::Unused
    } else if u.users < MIN_USERS {
        reasons.push(format!(
            "Only {} {} used it in the last {DAYS} days: too few to judge.",
            u.users,
            if u.users == 1 { "person" } else { "people" }
        ));
        Verdict::NotEnoughData
    } else {
        let mut broken = false;
        if let Some((_, before)) = stopped {
            reasons.push(format!(
                "Its success event stopped: {before} people reached it in the {DAYS} days before, none in the last {DAYS} days."
            ));
            short.push("nobody reaches its success event any more".to_owned());
            broken = true;
        }
        if let Some(s) = err_share.filter(|s| *s >= PAINFUL_ERRORS) {
            reasons.push(format!(
                "{} of the sessions that used it hit an error on its pages ({} of {}, last {DAYS} days).",
                pct1(s),
                m.errors.with_errors,
                m.errors.sessions
            ));
            short.push(one_in(s).map_or_else(
                || format!("{} of its sessions hit an error", pct1(s)),
                |w| format!("{w} hits an error"),
            ));
            broken |= s >= BROKEN_ERRORS;
        }
        if let Some(g) = group {
            let page = g.page.as_deref().unwrap_or(frictions::BEFORE_FIRST_PAGE);
            reasons.push(format!(
                "{} on {page} in {} of its recorded sessions (last {FRICTION_DAYS} days).",
                group_words(g),
                pct(g.share)
            ));
            short.push(format!("people struggle on {page}"));
        }
        if let Some(p) = slow_page {
            let v = p
                .p75
                .map(|v| crate::vitals::show("LCP", v))
                .unwrap_or_default();
            let why = p
                .cause
                .as_ref()
                .map_or_else(String::new, |c| format!(": {}", c.sentence.to_lowercase()));
            reasons.push(format!(
                "On {}, one visit in four waits {v} or more for the main content{why} (last {DAYS} days).",
                p.path
            ));
            short.push(format!("{} is slow", p.path));
        }
        if let Some((mean, n)) = rated.filter(|(mean, _)| *mean < PAINFUL_RATING) {
            reasons.push(format!(
                "Users rate it {mean:.1} out of 5 ({n} ratings, last {DAYS} days)."
            ));
            short.push(format!("users rate it {mean:.1} / 5"));
        }
        if broken {
            Verdict::Broken
        } else if reasons.is_empty() {
            Verdict::Healthy
        } else {
            Verdict::Painful
        }
    };

    // What could not be checked, said rather than read as fine.
    let judged = !matches!(verdict, Verdict::NotEnoughData | Verdict::Unused);
    unchecked.extend(
        m.unread
            .iter()
            .filter(|x| **x != Unread::Adoption)
            .map(|x| x.sentence().to_owned()),
    );
    if judged {
        match &m.struggle {
            None => unchecked.push("Struggle: the recordings could not be read.".to_owned()),
            Some(s) if s.seen == 0 => unchecked.push(format!(
                "Struggle: no recorded session saw it in the last {FRICTION_DAYS} days."
            )),
            Some(_) => {}
        }
        if !lost(Unread::Speed) && m.speed.is_none_or(|(_, n)| n < crate::insights::MIN_GROUP) {
            unchecked.push("Speed: too few page speed measurements on its pages.".to_owned());
        }
        if rated.is_none() {
            unchecked.push(format!(
                "Feedback: fewer than {MIN_RATINGS} ratings in the last {DAYS} days."
            ));
        }
    }

    let summary = match verdict {
        Verdict::NotEnoughData | Verdict::Unused => reasons.first().cloned().unwrap_or_default(),
        Verdict::Broken => format!("{}.", capital(&short.join(", and "))),
        Verdict::Painful => format!("{}, but {}.", adoption(u), short.join(" and ")),
        Verdict::Healthy => format!(
            "{}; nothing stands out in its errors, frictions, speed or feedback.",
            adoption(u)
        ),
    };

    let signals = signals(&m, verdict, slow_page);
    let pages = m.pages;
    let (frictions, frictions_note, struggle) = match m.struggle {
        Some(s) => (
            shown(s.groups),
            Some(s.note),
            Some((s.seen, s.touched, s.touched_before)),
        ),
        None => (Vec::new(), None, None),
    };
    FeatureHealth {
        feature: key.to_owned(),
        name: name.to_owned(),
        environment: environment.to_owned(),
        verdict,
        label: verdict.label(),
        tone: verdict.tone(),
        summary,
        reasons,
        unchecked,
        unread: m.unread,
        signals,
        frictions,
        frictions_note,
        pages,
        roles: m.roles,
        measures: MeasuresOut {
            use_: m.use_,
            errors: m.errors,
            struggle,
            speed: m.speed,
            feedback: m.said,
        },
        note: format!(
            "Use, errors, speed and feedback: last {DAYS} days, against the {DAYS} before. \
             Struggle: last {FRICTION_DAYS} days, from recorded sessions."
        ),
    }
}

/// The five tiles.
fn signals(m: &Measures, verdict: Verdict, slow_page: Option<&PageHealth>) -> Vec<Signal> {
    let u = &m.use_;
    let judged = !matches!(verdict, Verdict::NotEnoughData | Verdict::Unused);
    let tile = |label, value: String, change: String, detail: String, tone, counts| Signal {
        label,
        value,
        change,
        detail,
        tone,
        counts,
    };
    let unread = |label: &'static str| {
        tile(
            label,
            "—".to_owned(),
            "Unavailable".to_owned(),
            "Could not be read right now".to_owned(),
            "muted",
            false,
        )
    };

    // Used by: share of active users, and how it moved in points.
    let share = (u.active > 0).then(|| u.users as f64 / u.active as f64);
    let prev = (u.prev_active > 0).then(|| u.prev_users as f64 / u.prev_active as f64);
    let (change, tone) = match (share, prev) {
        (Some(s), Some(p)) => {
            let d = ((s - p) * 100.0).round();
            if d >= 1.0 {
                (format!("↑ {d:.0} pts"), "good")
            } else if d <= -1.0 {
                (
                    format!("↓ {:.0} pts", -d),
                    if d <= -5.0 && !m.retiring {
                        "warn"
                    } else {
                        "muted"
                    },
                )
            } else {
                ("= same".to_owned(), "muted")
            }
        }
        (Some(_), None) => ("new".to_owned(), "muted"),
        _ => (String::new(), "muted"),
    };
    let lost = |x: Unread| m.unread.contains(&x);
    let adoption = if lost(Unread::Adoption) {
        unread("Used by")
    } else {
        tile(
            "Used by",
            share.map_or_else(|| "—".to_owned(), pct),
            change,
            format!("{} of {} active users", u.users, u.active),
            tone,
            true,
        )
    };

    // Sessions with errors on its pages.
    let e = &m.errors;
    let errors = match e.share() {
        _ if lost(Unread::Errors) => unread("Sessions with errors"),
        None => tile(
            "Sessions with errors",
            "—".to_owned(),
            "No session".to_owned(),
            format!("Last {DAYS} days"),
            "muted",
            false,
        ),
        Some(s) => {
            let change = e.prev_share().map_or_else(String::new, |p| {
                if (s - p).abs() < 0.005 {
                    "= same".to_owned()
                } else {
                    format!("{} from {}", if s > p { "↑" } else { "↓" }, pct1(p))
                }
            });
            let tone = if e.sessions < MIN_SESSIONS {
                "muted"
            } else if s >= PAINFUL_ERRORS {
                "bad"
            } else if e.with_errors == 0 {
                "good"
            } else {
                "muted"
            };
            tile(
                "Sessions with errors",
                pct1(s),
                change,
                format!(
                    "{} of {} sessions",
                    e.with_errors.min(e.sessions),
                    e.sessions
                ),
                tone,
                e.sessions >= MIN_SESSIONS,
            )
        }
    };

    // Struggle: recorded sessions with a friction.
    let struggle = match &m.struggle {
        None => tile(
            "Struggle",
            "—".to_owned(),
            "Unavailable".to_owned(),
            "Recordings could not be read".to_owned(),
            "muted",
            false,
        ),
        Some(s) if s.seen == 0 => tile(
            "Struggle",
            "—".to_owned(),
            "Not recorded".to_owned(),
            format!("No recorded session, last {FRICTION_DAYS} days"),
            "muted",
            false,
        ),
        Some(s) => {
            let (t, b) = (s.touched as f64, s.touched_before as f64);
            let trend = if s.touched == 0 {
                String::new()
            } else if s.touched_before == 0 {
                ", new".to_owned()
            } else if t / b >= 2.0 {
                format!(", ↑ {:.0}×", t / b)
            } else if t / b >= 1.2 {
                ", ↑".to_owned()
            } else if t / b <= 0.8 {
                ", ↓".to_owned()
            } else {
                ", = same".to_owned()
            };
            let kinds: Vec<String> = s
                .kinds
                .iter()
                .take(2)
                .enumerate()
                .map(|(i, (k, _))| {
                    let w = frictions::word(*k);
                    if i == 0 {
                        w.to_owned()
                    } else {
                        w.to_lowercase()
                    }
                })
                .collect();
            let tone = if painful_group(&s.groups).is_some() {
                "warn"
            } else if s.touched == 0 {
                "good"
            } else {
                "muted"
            };
            tile(
                "Struggle",
                s.touched.to_string(),
                format!(
                    "{}{trend}",
                    if s.touched == 1 {
                        "session"
                    } else {
                        "sessions"
                    }
                ),
                if kinds.is_empty() {
                    format!("of {} recorded sessions", s.seen)
                } else {
                    kinds.join(", ")
                },
                tone,
                true,
            )
        }
    };

    // Speed: main content shown, p75 over its pages; the slow page's cause.
    let speed = match m.speed {
        _ if lost(Unread::Speed) => unread("Speed"),
        Some((v, n)) if n >= crate::insights::MIN_GROUP => {
            let r = crate::vitals::rating("LCP", v);
            let (word, tone) = match r {
                "good" => ("Good", "good"),
                "poor" => ("Poor", "bad"),
                _ => ("Needs work", "warn"),
            };
            let slow = slow_page.or_else(|| {
                m.pages
                    .iter()
                    .find(|p| p.rating == "needs-improvement" && p.cause.is_some())
            });
            let detail = slow
                .and_then(|p| p.cause.as_ref())
                .filter(|_| r != "good")
                .map_or_else(
                    || "Main content shown, p75".to_owned(),
                    |c| c.short.to_owned(),
                );
            tile(
                "Speed",
                crate::vitals::show("LCP", v),
                word.to_owned(),
                detail,
                tone,
                true,
            )
        }
        Some((_, n)) => tile(
            "Speed",
            "—".to_owned(),
            "Too few".to_owned(),
            format!("{n} measurements on its pages"),
            "muted",
            false,
        ),
        None => tile(
            "Speed",
            "—".to_owned(),
            "Not measured".to_owned(),
            "No page speed on its pages".to_owned(),
            "muted",
            false,
        ),
    };

    // Feedback: mean rating and answers; the latest words for admins.
    let feedback = match &m.said {
        None => tile(
            "Feedback",
            "—".to_owned(),
            "Unavailable".to_owned(),
            String::new(),
            "muted",
            false,
        ),
        Some(s) if s.total == 0 => tile(
            "Feedback",
            "—".to_owned(),
            "No answer yet".to_owned(),
            format!("Last {DAYS} days"),
            "muted",
            false,
        ),
        Some(s) => {
            let tone = match s.mean {
                Some(x) if s.rated >= MIN_RATINGS && x < PAINFUL_RATING => "bad",
                Some(x) if s.rated >= MIN_RATINGS && x >= 4.0 => "good",
                _ => "muted",
            };
            tile(
                "Feedback",
                s.mean
                    .map_or_else(|| "—".to_owned(), |x| format!("{x:.1} / 5")),
                format!(
                    "{} {}",
                    s.total,
                    if s.total == 1 { "answer" } else { "answers" }
                ),
                s.latest
                    .as_deref()
                    .map_or_else(|| format!("Last {DAYS} days"), |t| format!("“{t}”")),
                tone,
                s.rated >= MIN_RATINGS,
            )
        }
    };
    let mut out = vec![adoption, errors, struggle, speed, feedback];
    if !judged {
        for s in &mut out {
            s.counts = false;
        }
    }
    out
}
