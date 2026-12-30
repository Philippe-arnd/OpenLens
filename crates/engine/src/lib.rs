//! Commands shared by the dashboard, the CLI and the MCP server.
//!
//! Every user-visible number is computed here, once, from the KPI
//! definitions in `docs/kpis.md`. Front ends only render what these
//! commands return.
//!
//! Layer: L3 (see `docs/architecture.md`).

use chrono::{Duration, Utc};
use openlens_featuremap::FeatureMap;
use openlens_query::{QueryEngine, QueryError};
use serde::Serialize;
use serde_json::{Map, Value};

/// Account health, when the app sends `account` (#719, D-117).
pub mod accounts;
mod acquisition;
/// A flag's difference less what people already did before (#1100, D-245).
pub mod adjust;
/// The sessions browsing agents made, apart from people (#1094, D-233).
pub mod agent_visitors;
/// What becomes of the AI features' answers (#1101, D-221).
pub mod ai_outcomes;
/// The findings as pages show them (#1148, D-212).
pub mod analysed;
/// Comparisons that may be read at any time (#1095, D-243).
pub mod anytime;
mod app_text;
/// Who uses a project: solo (2 identified users at most) or normal (#1002, D-160).
pub mod audience;
mod board;
/// The board's server side: key actions and the 5xx share (#623).
pub mod board_backend;
mod board_blocks;
pub mod board_cost;
pub mod board_curves;
mod board_detail;
/// Friction cards and account numbers on the board (#1060).
pub mod board_focus;
mod board_kept;
mod board_people;
mod board_range;
mod board_sessions;
mod board_success;
mod board_unread;
/// The board's newest release, compared (#614, #615, #1145).
pub mod board_verdict;
/// *Since your visit* on the board (#1060, D-168).
pub mod board_visit;
mod board_window;
/// The change brief: what a coding agent reads before it touches a
/// feature or a set of files (#1088, D-188).
pub mod brief;
pub mod candidates;
/// Capacity follows the host: one disk budget drives recordings a day (#606, D-088).
pub mod capacity;
/// The share of the pages served that a browser reported (#1099, D-241).
pub mod capture_coverage;
pub mod churn;
/// How much a share varies between people (#1095, D-243).
pub mod clusters;
/// The people a follow-up question asks: a cohort chosen by behaviour
/// (#1131, D-186).
pub mod cohorts;
pub mod commands;
/// Control charts for small and uneven samples (#1096, D-244).
pub mod control_chart;
pub mod delivery;
/// Outgoing dependencies per external host (#608, D-090).
pub mod dependencies;
pub mod deploys;
mod digest;
pub mod digest_week;
mod drift;
pub mod environments;
mod errors;
mod events;
/// What the data allow to say, for an agent that concludes itself (#1095,
/// D-243).
pub mod evidence;
mod explore;
/// A feature's health in words (#1062, D-169).
pub mod feature_health;
mod feature_paths;
mod feature_signals;
/// What users say: `$feedback` per rating and feature (#718, D-116).
pub mod feedback;
/// How each feedback theme's people behave against the feature's other
/// users (#1128, D-185).
pub mod feedback_behaviour;
/// Feedback themes: what the configured model grouped each feature's
/// texts into, while a project admin has it on (#1127, D-184).
pub mod feedback_themes;
/// Findings: the conclusions the agent and the owner record (#1144, D-209).
pub mod findings;
pub mod flows;
pub mod forms;
/// The session digest's friction moments grouped across recorded
/// sessions (#961, D-155).
pub mod frictions;
pub mod goals;
pub mod handbook;
/// The impact of a change before its merge, and the guardrails its release
/// lists first (#1089, D-247).
pub mod impact;
pub mod inforce;
mod insights;
mod keylist;
/// The lifecycle: visitor → account → activated → paid → retained (#708, D-111).
pub mod lifecycle;
mod long;
/// Planned maintenance windows (#563, D-076).
pub mod maintenance;
mod mapdays;
pub mod maphealth;
pub mod mapsessions;
pub mod mapshape;
/// How people feel: the mood check's net score with its range (#1118, D-178).
pub mod mood_score;
/// The share of *Not great* answers as a KPI, a goal and a ticket measure
/// (#1124, D-187).
pub mod not_great;
pub mod outcomes;
pub mod owners;
mod pages;
mod people;
pub mod performance;
mod person_days;
pub mod person_story;
pub mod plans;
/// Whom a number of people counts, with anonymous users (#1234, D-322).
pub mod population;
/// The 95% range of a rate or a change, and careful rankings (#1097, D-240).
pub mod ranges;
pub mod reach;
pub mod reads;
/// The journeys people really take, as a spec for end-to-end tests
/// (#1093, D-248).
pub mod real_journeys;
pub mod recorded_page;
/// Recurring revenue from the app's subscriptions (#1102, D-251).
pub mod recurring;
pub mod relations;
/// The features each release touched, from its changed files and the map's
/// code paths (#576).
pub mod release_features;
/// The git host link, read side: commits, pull requests and notes per
/// release (#574, D-093).
pub mod release_git;
pub mod release_write;
pub mod releases;
pub mod replay_rate;
mod revenue;
/// The app's rhythm, learnt from the days people use it (#1098, D-226).
pub mod rhythm;
pub mod rollups;
pub mod routes;
pub mod rules;
/// Runtime health per release (#610, D-087).
pub mod runtime;
/// Searches with no result and help asked for (#1104, D-220).
pub mod searches;
/// One recorded session as a short list of moments (#961, D-154).
pub mod session_digest;
mod session_over;
pub mod shares;
mod sim;
pub mod slo;
mod spans;
pub mod stats;
/// What each feature costs against what it gives (#1082, D-176).
pub mod subtraction;
mod task_value;
mod tasks;
pub mod teams;
pub mod tracking;
pub mod ttfb;
mod unavailable;
pub mod unhappy;
/// The shape of use: active days and growth accounting (#1105, D-227).
pub mod use_shape;
mod variants;
pub mod verdict;
/// The backend of a release's comparison, ready to show (#623).
pub mod verdict_backend;
mod verdict_read;
/// The board's Visitors block (#709, D-111).
pub mod visitors;
pub mod vital_parts;
pub mod vitals;
mod weeks;
mod whole;
pub use acquisition::{AcquisitionRow, SIGNED_IN_ANONYMOUSLY, Touch, acquisition, never_linked};
pub use board::{board, board_reusing, filter_options};
pub use board_cost::{Estimate, estimate};
pub use board_curves::{CurveDay, Curves, FeatureCurve};
pub use board_detail::{
    Detail, FullBoard, ReadAt, board_detail, paths_to_success, retention_cohorts,
};
pub use board_kept::PeriodBlocks;
pub use board_unread::{BoardBlock, UnreadBeside, UnreadBlock, UnreadReason};
pub use board_window::{BoardWindow, Period, ReleaseMarker};
pub use churn::{ChurnLine, ChurnReport, QuietUser, churn, churned_sessions};
pub use digest::{
    Delta, Digest, DigestSection, MapChange, MapStatus, PeopleDelta, RELEASE_LINES, digest,
    digest_markdown, digests_markdown, mark_map_changes, older_findings, release_lines,
    release_week,
};
pub use errors::{
    ErrorGroup, FailedRequests, LINKED_MAX, LinkedSession, Origin, ReachSplit, error_groups,
    error_groups_of, failed_requests, mark_replays,
};
pub use events::*;
pub use explore::*;
pub use feature_paths::{FeaturePaths, RoleMatrix, feature_paths, feature_task_time, role_matrix};
pub use feature_signals::{FeatureRow, Signal};
pub use flows::{Flow, FlowLink, FlowQuery, flows};
pub use inforce::{History, MapAt};
pub use insights::{CohortStats, FlagCohort, Funnel, FunnelStep, Journey, Readiness};
pub use long::{Long, new_release};
pub use mapdays::feature_relations;
pub use maphealth::{FeatureContext, MapHealth, feature_context, map_health, map_health_in};
pub use pages::{
    ClickMap, DESKTOP_FROM, Hotspot, MAP_CELLS, MAP_COLUMNS, MAP_ROW, PageStats, SurveyResults,
    TABLET_FROM, Viewport, ViewportClicks, click_map, page_elements, pages, sessions_on_path,
    survey_results,
};
pub use people::*;
pub use reads::MapLive;
pub use relations::Relation;
pub use replay_rate::{ReplayRate, replay_rate};
pub use revenue::{Money, Revenue, revenue};
pub use task_value::TaskValue;
pub use tasks::{RetentionRow, RetentionTrend, TaskTime, Trend, retention_trend};
pub use variants::*;
pub use vital_parts::{Culprit, DeviceVital};
pub use vitals::{PageVital, VitalGuide, VitalReport, vitals, vitals_guide};

/// Engine errors.
#[derive(Debug, thiserror::Error)]
pub enum EngineError {
    /// Query failed.
    #[error(transparent)]
    Query(#[from] QueryError),
    /// A filter value is not acceptable.
    #[error("invalid filter: {0}")]
    InvalidFilter(&'static str),
    /// Blocks of a board that something had to be decided from (#1206).
    #[error("part of the board could not be read now: {0}")]
    Unread(String),
}

/// Result alias.
pub type Result<T> = std::result::Result<T, EngineError>;

/// The time window of the board's period blocks (D-161, D-060).
#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, serde::Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Window {
    /// Each block keeps its fixed window (7, 14 or 30 days): what alerts,
    /// goals, the digest, Ask and shared boards read.
    #[default]
    Fixed,
    /// The last 7 × 24 hours against the 7 × 24 hours before, whatever
    /// the releases (D-161, as the portfolio's D-149): the board pages.
    /// The releases first seen in it are markers on its daily chart.
    /// It was "since the current release" (D-055), named `release`, which
    /// still reads as this one.
    #[serde(alias = "release")]
    Rolling,
    /// From the first day to the last, both included, in the reader's
    /// days (D-137), against the same length before (D-060). At most 400
    /// days, none in the future, within the 400 days kept (D-015).
    Range {
        /// First day.
        from: chrono::NaiveDate,
        /// Last day (today at the latest).
        to: chrono::NaiveDate,
    },
    /// While `release` was the environment's newest: from its first event
    /// to the first event of the next release, or now (D-060).
    Since {
        /// The release, one `releases.list` shows for the environment.
        release: String,
    },
}

/// Filters every board number honours. No other knobs (D-014).
#[derive(Debug, Clone, Serialize, serde::Deserialize)]
pub struct Filters {
    /// Environment (default `production`).
    pub environment: String,
    /// Raw role value, or all roles.
    pub role: Option<String>,
    /// Release, or all releases.
    pub release: Option<String>,
    /// Include the team's own users (identified with `internal: true`).
    /// Off by default: on a small app the team's clicks would weigh a lot.
    pub internal: bool,
    /// The time zone (IANA name) where a day and a week start: the
    /// reader's, else UTC (D-137). A project owns none.
    pub tz: String,
    /// The window of the board's period blocks (D-161): fixed unless a
    /// board page asks for the rolling 7 days.
    #[serde(default)]
    pub window: Window,
}

impl Default for Filters {
    fn default() -> Self {
        Self {
            environment: "production".into(),
            role: None,
            release: None,
            internal: false,
            tz: "UTC".into(),
            window: Window::Fixed,
        }
    }
}

/// Quote a user-supplied value as a SQL string literal. Values are bounded
/// and restricted to printable characters, then single quotes are doubled.
/// Bind a value from a request to a placeholder of `p` (#310).
pub(crate) fn bind(p: &mut openlens_sqlgen::Params, v: &str) -> Result<String> {
    p.bind(v).map_err(|_| EngineError::InvalidFilter("value"))
}

fn lit(v: &str) -> Result<String> {
    openlens_sqlgen::lit(v).map_err(|_| EngineError::InvalidFilter("value"))
}

impl Filters {
    /// The values of `clause`'s placeholders (#310).
    pub(crate) fn params(&self) -> Result<openlens_sqlgen::Params> {
        let mut p = openlens_sqlgen::Params::new();
        let bad = |_| EngineError::InvalidFilter("value");
        p.set("env", &self.environment).map_err(bad)?;
        if let Some(r) = &self.role {
            p.set("role", r).map_err(bad)?;
        }
        if let Some(r) = &self.release {
            p.set("release", r).map_err(bad)?;
        }
        Ok(p)
    }

    /// WHERE clause for these filters plus a time window of `days`.
    /// `expr` (a UTC timestamp) as wall-clock time in the reader's zone,
    /// for `date_trunc` and casts to a date.
    pub(crate) fn local(&self, expr: &str) -> Result<String> {
        if self.tz == "UTC" {
            return Ok(expr.to_owned());
        }
        if self.tz.is_empty()
            || self.tz.len() > 64
            || !self
                .tz
                .bytes()
                .all(|b| b.is_ascii_alphanumeric() || b"/_+-".contains(&b))
        {
            return Err(EngineError::InvalidFilter("timezone"));
        }
        Ok(format!(
            "to_local_time(arrow_cast({expr}, 'Timestamp(Microsecond, Some(\"{}\"))'))",
            self.tz
        ))
    }

    /// The local day of the `timestamp` column, as `YYYY-MM-DD`.
    pub(crate) fn day(&self) -> Result<String> {
        if self.tz == "UTC" {
            return Ok("date".to_owned());
        }
        Ok(format!(
            "CAST(CAST({} AS DATE) AS VARCHAR)",
            self.local("timestamp")?
        ))
    }

    fn clause(&self, days: i64) -> Result<String> {
        self.clause_at(days, Utc::now())
    }

    /// [`Filters::clause`], with the window's first day taken at `now`.
    fn clause_at(&self, days: i64, now: chrono::DateTime<Utc>) -> Result<String> {
        self.clause_span(Span::days(days), now)
    }

    /// WHERE clause for these filters over the span `s`, its days taken
    /// at `now` (D-055).
    fn clause_span(&self, s: Span, now: chrono::DateTime<Utc>) -> Result<String> {
        let since = (now - Duration::seconds(s.start)).format("%Y-%m-%d");
        // The values are placeholders, filled from `params()` (#310): the
        // engine runs every query of a function on `q.with_params`.
        // The bounds are the instants `now` gives, not the query's own
        // `now()`: the span was resolved from `now` (a release window
        // starts at the release's first event), and the query runs later,
        // which moved the release's first events out of its window (#568).
        let mut w = format!(
            "date >= '{since}' AND timestamp >= {}",
            before(now, s.start)
        );
        if s.end > 0 {
            let until = (now - Duration::seconds(s.end)).format("%Y-%m-%d");
            w.push_str(&format!(
                " AND date <= '{until}' AND timestamp < {}",
                before(now, s.end)
            ));
        }
        w.push_str(" AND environment = $env");
        if self.role.is_some() {
            w.push_str(" AND role = $role");
        }
        if self.release.is_some() {
            w.push_str(" AND release = $release");
        }
        if !self.internal {
            // A lookup, not `NOT IN (SELECT … FROM persons)`: that anti join
            // was built on the events and returned them as one batch (#444).
            w.push_str(" AND NOT is_internal(distinct_id)");
        }
        Ok(w)
    }
}

/// A span of time before now: from `start` seconds ago to `end` seconds
/// ago (`end` 0: until now). The fixed windows are spans of whole days
/// ending now; a board window and its comparison are any span (D-055, D-060).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct Span {
    /// Seconds before now the span starts.
    pub start: i64,
    /// Seconds before now the span ends.
    pub end: i64,
}

impl Span {
    /// The last `days` days.
    pub(crate) fn days(days: i64) -> Self {
        Self {
            start: days * 86_400,
            end: 0,
        }
    }
}

/// An SQL interval of `secs` seconds, in days when it is whole days (the
/// fixed windows' clause is unchanged).
/// The instant `secs` seconds before `now`, as a SQL timestamp literal
/// (UTC, to the microsecond).
fn before(now: chrono::DateTime<Utc>, secs: i64) -> String {
    let t = now - Duration::seconds(secs);
    format!(
        "CAST('{}' AS TIMESTAMP)",
        t.format("%Y-%m-%dT%H:%M:%S%.6fZ")
    )
}

/// Headline user numbers.
#[derive(Debug, Clone, Default, Serialize)]
pub struct Users {
    /// Distinct identified users, last 24 h.
    pub dau: i64,
    /// Distinct users, last 7 days.
    pub wau: i64,
    /// Distinct users, last 30 days.
    pub mau: i64,
    /// DAU / MAU.
    pub stickiness: f64,
    /// Its 95% range (#1097, D-240), as every `*_range` below; none
    /// without a user.
    pub stickiness_range: Option<ranges::Range>,
    /// Users back in the last 30 days after being inactive for longer
    /// than the churn window; none on a board without its parts on demand
    /// ([`FullBoard`], #1198), which did not read them.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub resurrected: Option<i64>,
    /// Visitors who were never identified, last 30 days (not in the user
    /// counts above).
    pub anonymous: i64,
    /// Everybody who came on an average day of these 30, with anonymous
    /// users: rounded once, so it can be one away from `mau` and `anonymous`
    /// added up. None when these two are whole people.
    #[serde(skip)]
    pub everyone: Option<i64>,
    /// Known users: identified users seen in the last 90 days, the
    /// denominator of the active shares (docs/kpis.md).
    pub known: i64,
}

impl Users {
    /// Everybody of the last 30 days, users and visitors.
    #[must_use]
    pub fn all_visitors(&self) -> i64 {
        self.everyone.unwrap_or(self.mau + self.anonymous)
    }

    /// Share of known users active in the last 24 h.
    #[must_use]
    pub fn dau_share(&self) -> f64 {
        share(self.dau, self.known)
    }

    /// Share of known users active in the last 30 days.
    #[must_use]
    pub fn mau_share(&self) -> f64 {
        share(self.mau, self.known)
    }
}

fn share(n: i64, of: i64) -> f64 {
    if of > 0 {
        (n as f64 / of as f64).min(1.0)
    } else {
        0.0
    }
}

/// Session numbers, last 7 days.
#[derive(Debug, Clone, Default, Serialize)]
pub struct Sessions {
    /// Number of sessions.
    pub count: i64,
    /// Mean duration of non-bounce sessions, seconds.
    pub avg_secs: f64,
    /// Share of single-event sessions.
    pub bounce_rate: f64,
    /// Its 95% range; none without a session.
    pub bounce_rate_range: Option<ranges::Range>,
    /// Share of sessions with at least one `$error`.
    pub error_rate: f64,
    /// Its 95% range; none without a session.
    pub error_rate_range: Option<ranges::Range>,
    /// Completed tasks (success events; feature uses without a map) per
    /// person and active day, everyone included (#1165).
    pub tasks_per_user_day: f64,
    /// Completed tasks per session, as the releases table counts them:
    /// shown, not judged (D-165).
    pub tasks_per_session: f64,
    /// The value number (D-165): task completion, else the share of
    /// sessions with a completed task.
    pub value: TaskValue,
}

/// One Web Vital at p75.
#[derive(Debug, Clone, Serialize)]
pub struct Vital {
    /// LCP, INP, CLS, FCP or TTFB.
    pub name: String,
    /// p75 value (ms, or unitless for CLS).
    pub p75: f64,
    /// good / needs-improvement / poor.
    pub rating: String,
    /// Samples.
    pub samples: i64,
}

/// Usage of one feature.
#[derive(Debug, Clone, Serialize)]
pub struct FeatureUse {
    /// Feature key.
    pub key: String,
    /// Display name from the feature map.
    pub name: Option<String>,
    /// Uses (events carrying the feature), by everyone, visitors included.
    pub uses: i64,
    /// Distinct users (identified people, D-191), never more than the
    /// active users.
    pub users: i64,
    /// Completed tasks: success events of this feature, by everyone,
    /// visitors included.
    pub completed: i64,
    /// Distinct users who reached the feature's success event.
    pub completed_users: i64,
    /// Sum over users of the distinct days they used the feature:
    /// `user_days / users` is the active days per user, a stickiness cue.
    /// Not with anonymous users: `users` is then the average of the days.
    pub user_days: i64,
    /// The share of the period's active users who used it, 0 to 1; none
    /// when these were not read. With anonymous users it is made from those
    /// of each day: the numbers shown are too rounded to divide (D-322).
    pub share: Option<f64>,
    /// The share of its users who reached its success event, made the same
    /// way; none without a user or a success event.
    pub success_rate: Option<f64>,
    /// Declared in the feature map.
    pub declared: bool,
}

impl FeatureUse {
    /// Every one of its users reached its success event (the map health
    /// finding `success_always`, #612).
    #[must_use]
    pub fn success_always(&self) -> bool {
        self.declared && self.success_rate.is_some_and(|r| r >= 1.0)
    }
}

/// Users per role.
#[derive(Debug, Clone, Serialize)]
pub struct RoleUsers {
    /// Raw role value (`None` without one).
    pub role: Option<String>,
    /// Distinct users, last 30 days; 0 for a role only visitors carry.
    pub users: i64,
}

/// KPIs of one release.
#[derive(Debug, Clone, Default, Serialize)]
pub struct ReleaseRow {
    /// Release name.
    pub release: String,
    /// First time seen.
    pub first_seen: String,
    /// Distinct users (identified people, else every visitor, D-191), as
    /// the release's verdict counts them.
    pub users: i64,
    /// Everyone, users and anonymous visitors (#1169, D-194).
    pub all_visitors: i64,
    /// Sessions.
    pub sessions: i64,
    /// Share of sessions with an error.
    pub error_rate: f64,
    /// Its 95% range (#1097, D-240); none without a session.
    pub error_rate_range: Option<ranges::Range>,
    /// Mean duration of non-bounce sessions, seconds.
    pub avg_secs: f64,
    /// Share of single-event sessions.
    pub bounce_rate: f64,
    /// Its 95% range; none without a session.
    pub bounce_rate_range: Option<ranges::Range>,
    /// Completed tasks per session: shown, not judged (D-165).
    pub tasks_per_session: f64,
    /// The value number of the release (D-165).
    pub value: TaskValue,
}

/// What the Focus board shows on its page. The rest of the board is
/// computed on demand ([`FullBoard`], #1198): it has no field here, so a
/// caller that needs it cannot take "not read" for "nothing there".
#[derive(Debug, Clone, Default, Serialize)]
pub struct Board {
    /// Solo (2 identified users at most over 30 days) or normal (#1002, D-160).
    pub audience: audience::Audience,
    /// Filters applied.
    pub filters: Option<Filters>,
    /// All events ever, all environments (drives the empty state).
    pub total_events: i64,
    /// User KPIs.
    pub users: Users,
    /// Session KPIs.
    pub sessions: Sessions,
    /// Daily active users, last 14 days, oldest first.
    pub dau_series: Vec<(String, i64)>,
    /// The daily curves of the window and the days before it (#1059):
    /// the tiles' sparklines, the Trends card and the most used features'
    /// curves; none for a window longer than a month.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub curves: Option<Curves>,
    /// Web Vitals at p75, last 7 days.
    pub vitals: Vec<Vital>,
    /// The visits where every page did well (D-374); none without a measure.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub performance: Option<performance::Performance>,
    /// The features used in the last 30 days, the most used first, then the
    /// declared ones nobody used.
    pub features: Vec<FeatureUse>,
    /// Users per role, last 30 days.
    pub roles: Vec<RoleUsers>,
    /// The churn rate and median lifetime of the Churn page (#616); none
    /// when the board did not read them.
    pub churn: Option<churn::ChurnLine>,
    /// The environment's 5 newest releases, newest first: names and first
    /// events. Their numbers are in [`Detail::releases`].
    #[serde(skip)]
    pub newest_releases: Vec<ReleaseMarker>,
    /// Set by the server (#614): the app's state now and its open
    /// incidents, for the status strip ("Production right now").
    #[serde(skip)]
    pub alerts: Option<commands::alerts::Status>,
    /// Set by the server for admins (#403, #614): required setup steps
    /// (done, total), for the status strip's Setup cell.
    #[serde(skip)]
    pub setup: Option<(usize, usize)>,
    /// Set by the server with [`Self::setup`]: every setup step, the
    /// optional ones included (done, total), for the page header's chip
    /// once the required ones are done (#1028 B6).
    #[serde(skip)]
    pub setup_steps: Option<(usize, usize)>,
    /// Set by the server for admins of every project (#777): *Get
    /// started* (done, total) while it is not done, for the compact line.
    #[serde(skip)]
    pub get_started: Option<(usize, usize)>,
    /// Set by the server with the board (#614, #1145): the newest release
    /// of the filtered environment compared with the days before it, and
    /// the finding on it; none when it was not asked for (the engine's own
    /// [`board`] compares no release).
    #[serde(skip_serializing_if = "Option::is_none")]
    pub latest_release: Option<board_verdict::LatestRelease>,
    /// The server side of the window (#623): key actions and the share of
    /// requests answered 5xx, from the route stats; none when the board
    /// did not read them.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub server: Option<board_backend::ServerLine>,
    /// What OpenLens sees (#1099, D-241): of the pages the server served in
    /// the window, the share a browser reported, against the one before;
    /// none when the board did not read it.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub capture_coverage: Option<capture_coverage::CaptureCoverage>,
    /// Set by the server (#617): goals, tickets and flags in flight, for
    /// the card next to the usage chart.
    #[serde(skip)]
    pub in_flight: commands::in_flight::InFlight,
    /// Set at each serving (#1148): the open findings and last analysis.
    pub analysed: analysed::Analysed,
    /// Set by the server (#718): feedbacks of the last 7 days per feature.
    #[serde(skip)]
    pub feedback_week: Vec<(String, i64)>,
    /// Set by the server with the board (#1060): the friction groups
    /// ([`commands::frictions::board_groups`]); none when they were not read.
    #[serde(skip)]
    pub frictions: Option<Vec<frictions::Group>>,
    /// Set by the server with the board (#1060): the active accounts,
    /// for their tile; none when no account is judged.
    #[serde(skip)]
    pub accounts: Option<board_focus::AccountsTile>,
    /// Set by the server with the board (D-281): what it reads beside it
    /// and could not.
    #[serde(skip)]
    pub unread_beside: UnreadBeside,
    /// Set by the server for the viewer of the board page (#1060,
    /// D-168): what changed since their last visit.
    #[serde(skip)]
    pub since_visit: Option<board_visit::SinceVisit>,
    /// Environments seen; the server keeps the ones to offer
    /// ([`environments::offered`], #802).
    pub environments: Vec<String>,
    /// Set by the server (#802): hosts stored as `unknown` that no rule
    /// classifies yet, shown on the `unknown` entry of the selector.
    #[serde(skip)]
    pub unclassified_hosts: usize,
    /// Raw role values no rule of the feature map matches, with user counts.
    pub role_gaps: Vec<(String, i64)>,
    /// Upgrades, downgrades and plan gaps (#712, D-113); none when the
    /// feature map declares no plans, so an app without plans shows
    /// nothing about them.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub plans: Option<plans::PlanMoves>,
    /// How people feel (#1118, D-178): the mood check's answers over the
    /// window (else the last 7 days) against the window before, counts
    /// only; none when neither showed a prompt or got an answer.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub mood: Option<mood_score::MoodScore>,
    /// Version of the feature map in use, if any.
    pub map_version: Option<i64>,
    /// Declared features whose quiet spell the map expects (#1080, D-172),
    /// with why (`retiring`, `occasional` or `monthly`): the "Not used"
    /// tag of the Features table reads it.
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub quiet: Vec<(String, &'static str)>,
    /// Each recent flag's sessions against everyone else.
    pub flag_cohorts: Vec<FlagCohort>,
    /// The window of the period blocks and its comparison, when the
    /// board was asked for one (D-161, D-060); none: the fixed windows.
    pub window: Option<BoardWindow>,
    /// The sessions block over the last 7 days (rolling), whatever the
    /// window, when the period blocks read another window: the portfolio's
    /// Outcomes (#953, D-149). None: `sessions` already covers those 7 days.
    #[serde(skip)]
    pub sessions_7d: Option<Sessions>,
    /// The lifecycle of the window (#708, D-111), the same numbers as the
    /// `lifecycle` command for these filters; none when the window has no
    /// account created, no anonymous visitor and no active existing user
    /// (#1006).
    #[serde(skip_serializing_if = "Option::is_none")]
    pub lifecycle: Option<lifecycle::Lifecycle>,
    /// The anonymous traffic of the window (#709, D-111): entry pages and
    /// channels with their signup rate; none without anonymous sessions.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub visitors: Option<visitors::Visitors>,
    /// The sessions by agents of the window (#1094, D-233), in no other
    /// number of the board; none without any, or outside production.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub agent_visitors: Option<agent_visitors::AgentVisitors>,
    /// Whom its numbers of people stand for, when some users are measured
    /// anonymously (D-322): those of several days are then daily averages.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub population: Option<population::Population>,
    /// Set at each serving (D-264): when these numbers were computed, when
    /// that is over a minute ago and newer events are not in them yet.
    /// None: they are live.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub computed_at: Option<chrono::DateTime<Utc>>,
    /// Set at each serving (D-313): why the last attempt to compute it again
    /// gave no board. These numbers are from before it. None: it gave one.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub refresh_failed: Option<UnreadReason>,
    /// When the oldest of its long numbers was counted (D-266), when that is
    /// over a minute ago and before the rest: `users.mau`, `users.known`,
    /// `users.anonymous`, `visitors`, `accounts` and
    /// `window.releases_in_window`, and the revenue shown with it. None:
    /// they are as recent as the others.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub long_computed_at: Option<chrono::DateTime<Utc>>,
    /// Closed UTC days the board reads that it cannot count (#489, D-070):
    /// their events are gone (cold tier, retention) and their rollups were
    /// not made with the map in force, so they count nobody. Oldest first.
    pub unavailable_days: Vec<String>,
    /// The blocks that could not be read (#1206, D-269), and why; none
    /// when all were. Their fields are empty and mean nothing.
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub unread: Vec<UnreadBlock>,
    /// When it read its events, for the parts on demand ([`board_detail()`]).
    #[serde(skip)]
    pub read: Option<ReadAt>,
}

fn int(row: &Map<String, Value>, k: &str) -> i64 {
    row.get(k).and_then(Value::as_i64).unwrap_or(0)
}
fn float(row: &Map<String, Value>, k: &str) -> f64 {
    row.get(k).and_then(Value::as_f64).unwrap_or(0.0)
}
fn text(row: &Map<String, Value>, k: &str) -> Option<String> {
    row.get(k).and_then(Value::as_str).map(str::to_owned)
}
/// `s`, the body of a JSON string cut out of `properties`, with its escapes
/// undone; as it is when it is not one.
fn unescaped(s: String) -> String {
    serde_json::from_str(&format!("\"{s}\"")).unwrap_or(s)
}

use vitals::rating;

/// The event source: the raw `events` table, or, with a feature map, a
/// projection where `role` is the canonical role and `feature` includes
/// route-matched features. Every query reads from this, so the map applies
/// everywhere without rewriting stored data.
pub fn source(map: Option<&FeatureMap>) -> String {
    source_from(map, "events")
}

/// [`source`] over `from` (a table or CTE with the columns of `events`)
/// instead of `events`: a query resolves the map only on the rows it
/// kept (D-072).
pub(crate) fn source_from(map: Option<&FeatureMap>, from: &str) -> String {
    match map {
        None if from == "events" => "events".into(),
        None => format!("(SELECT * FROM {from}) AS events"),
        Some(m) => {
            let (role, feature) = lookups(m);
            format!(
                "(SELECT uuid, event, distinct_id, session_id, timestamp, received_at, url, path, \
                 account, plan, environment, release, flags, properties, date, {VITAL_COLUMNS}, {FACT_COLUMNS}, \
                 {role} AS role, {feature} AS feature, feature AS {OWN_FEATURE} FROM {from}) AS events"
            )
        }
    }
}

/// The column of a projection [`source`] makes with a map that keeps the
/// feature an event named itself (`$feature`, from a `data-feature`
/// ancestor of a click), before the map's routes and success events
/// claim it (#988, D-158). A click whose `feature` is set but whose own
/// feature is not fell back to its page's feature.
const OWN_FEATURE: &str = "own_feature";

/// The column of `src` (a [`source`]) holding an event's own feature:
/// [`OWN_FEATURE`] in a map's projection, else `feature` itself (no map
/// resolves anything there).
#[must_use]
pub(crate) fn own_feature(src: &str) -> &'static str {
    if src.contains(&format!(" AS {OWN_FEATURE} ")) {
        OWN_FEATURE
    } else {
        "feature"
    }
}

/// The role and feature expressions of `map` (#446): calls to functions
/// that apply its rules in Rust, defined once per set of rules, or the
/// reference `CASE` expressions when the rules cannot be applied in Rust
/// with the same result.
pub(crate) fn lookups(m: &FeatureMap) -> (String, String) {
    use std::hash::{Hash, Hasher};
    let (role_sql, feature_sql) = (m.role_sql(), m.feature_sql());
    // The SQL is the rules, written out: same SQL, same functions.
    let mut h = std::collections::hash_map::DefaultHasher::new();
    (&role_sql, &feature_sql).hash(&mut h);
    let id = h.finish();
    let (role_fn, feature_fn) = (
        format!("role_of_{id:016x}"),
        format!("feature_of_{id:016x}"),
    );
    let defined = openlens_query::functions::is_defined(&role_fn)
        && openlens_query::functions::is_defined(&feature_fn);
    if !defined {
        let Some(r) = openlens_featuremap::Resolver::new(m) else {
            return (role_sql, feature_sql);
        };
        let r = std::sync::Arc::new(r);
        let rr = r.clone();
        openlens_query::functions::define(
            &role_fn,
            1,
            std::sync::Arc::new(move |a: &[Option<&str>], out: &mut String| {
                match rr.role(a.first().copied().flatten()) {
                    Some(v) => {
                        out.push_str(&v);
                        true
                    }
                    None => false,
                }
            }),
        );
        openlens_query::functions::define(
            &feature_fn,
            3,
            std::sync::Arc::new(move |a: &[Option<&str>], out: &mut String| {
                let arg = |i: usize| a.get(i).copied().flatten();
                match r.feature(arg(0), arg(1), arg(2)) {
                    Some(v) => {
                        out.push_str(v);
                        true
                    }
                    None => false,
                }
            }),
        );
    }
    (
        format!("{role_fn}(role)"),
        format!("{feature_fn}(event, path, feature)"),
    )
}

/// Whether `distinct_id` is a user (#1163, D-150, D-191): the one rule of
/// every number called "users". A user is an identified person (`persons`);
/// a project that never identified anyone outside its team counts every
/// visitor. The `$server` pseudo user of server events (#593 D) is never a
/// user. Somebody signed in and anonymous is one, for a day: a number over
/// several days, or that follows people, is in [`population`] (D-322). The team is left out by the filters' clause, unless it is asked
/// for ([`Filters::internal`]).
///
/// `is_user` is a function of the query layer, which holds the rule, so it
/// also works inside an aggregate (see [`USERS`]). It is a lookup, not
/// `IN (SELECT person FROM persons)`: with a fallback that form was 20×
/// slower, or returned rows out of order (#159).
pub(crate) const USER: &str = "is_user(distinct_id)";

/// How many users the rows hold, beside events, sessions or visitors that
/// are counted on all traffic (#1163, D-191).
pub(crate) const USERS: &str =
    "count(DISTINCT CASE WHEN is_user(distinct_id) THEN distinct_id END)";

/// Not the `$server` pseudo user (`openlens_event::names::SERVER_ID`,
/// #593 D): server events tied to no user are no visitor either.
pub(crate) const NOT_SERVER: &str = "distinct_id <> '$server'";

/// Whether the project said that anyone outside its team signed in, in
/// detail (the `persons` table is cached) or anonymously: `openlens-cli
/// verify` identifies a test person marked internal, which must not end the
/// fallback of [`USER`] (#1163). Only for what depends on the answer itself;
/// to count users, use [`USER`].
pub(crate) async fn any_person(q: &QueryEngine, project: &str) -> Result<bool> {
    if q.daily(project).await?.on() {
        return Ok(true);
    }
    let rows = q
        .sql(
            project,
            "SELECT count(*) AS n FROM persons WHERE NOT internal",
        )
        .await?
        .rows;
    Ok(rows.first().map_or(0, |r| int(r, "n")) > 0)
}

/// Events a person does on purpose: the rule `session_day` is rolled up
/// with, so the board's sessions read from the events and from the rollup
/// agree on bounces (D-041, D-047).
pub(crate) use openlens_query::INTERACTION;

/// The errors an event counts for, repeats included (#703, D-107), the
/// occurrences one `$error` row stands for, and the weight of a sampled
/// distribution-only event (#702, D-107).
pub(crate) use openlens_query::{ERROR_COUNT, OCCURRENCES, SAMPLE_WEIGHT};

/// The typed columns of a `$vital` (#449), written at ingestion.
const VITAL_COLUMNS: &str = "vital_name, vital_value, vital_device, vital_el, vital_kind, \
     vital_res, vital_ttfb, vital_load_delay, vital_load_time, vital_render_delay, \
     vital_input_delay, vital_processing, vital_presentation";

/// The typed error, acquisition and friction facts (#482), and TTFB's
/// parts, the network and interrupted requests (#971), written at ingestion.
const FACT_COLUMNS: &str = "vital_rating, error_message, error_source, error_stack, acq_channel, \
     acq_utm_source, acq_utm_campaign, acq_ref_host, click_rage, facts_version, ttfb_wait, \
     ttfb_dns, ttfb_connect, ttfb_tls, ttfb_server, net_rtt, net_type, request_interrupted";
