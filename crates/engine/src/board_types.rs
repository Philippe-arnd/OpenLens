//! The board as front ends read it: its headline numbers and its blocks.

use super::*;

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
    /// What `success_rate` is out of (with anonymous users, user-days).
    #[serde(skip)]
    pub success_of: i64,
    /// Declared in the feature map.
    pub declared: bool,
    /// The period before, and what changed since (#1312); none when there is
    /// none to compare with.
    #[serde(flatten)]
    pub before: Option<FeatureBefore>,
    /// Why this feature alone has no period before: the map did not hold it
    /// under this key.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub no_before: Option<String>,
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
    /// Who is new, back and gone since the period before (#1311); none
    /// without a window, or without a period before to compare with.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub movement: Option<Movement>,
    /// The errors that hit the most sessions of the period, and all its
    /// sessions with one (#1313); none without a window.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub top_errors: Option<TopErrors>,
    /// Web Vitals at p75, last 7 days.
    pub vitals: Vec<Vital>,
    /// The visits where every page did well (D-374); none without a measure.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub performance: Option<performance::Performance>,
    /// The features used in the last 30 days, the most used first, then the
    /// declared ones nobody used.
    pub features: Vec<FeatureUse>,
    /// Those whose use changed the most since the period before (#1312);
    /// none without one.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub feature_moves: Option<FeatureMoves>,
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
    /// Set at each serving (D-376): its measures with a goal, against it.
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub goal_standings: Vec<goals::GoalStanding>,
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
    /// [`Self::mood`] over the last 7 days, read with [`Self::sessions_7d`].
    #[serde(skip)]
    pub mood_7d: Option<mood_score::MoodScore>,
    /// Today so far, beside a window of whole days (D-373).
    #[serde(skip_serializing_if = "Option::is_none")]
    pub today: Option<Today>,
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
