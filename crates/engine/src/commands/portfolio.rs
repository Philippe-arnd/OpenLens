//! The portfolio (#717, D-118): one row per project the caller may see,
//! for a PM who runs several apps on one OpenLens. Each row reads what is
//! already there: the project's default board as the host keeps it (never
//! computed for this command: a project whose board is not kept yet says
//! *computing*, with the last compute time, like D-073), the last hourly
//! goals snapshot, the open incidents and the findings (#1148, D-212). Rows
//! are ordered by the highest priority the author of an open finding
//! gave, then by activity: OpenLens says of no project that it needs
//! attention.

use std::sync::Arc;
use std::time::Duration;

use serde::{Deserialize, Serialize};

use super::{Access, Caller, Command, Error, Host};
use crate::Board;
use crate::analysed::{self, Analysed, LastAnalysis};
use crate::board_verdict::LatestRelease;
use crate::findings::{self, Finding};
use crate::releases::PRODUCTION;

/// The default board of a project as the host keeps it (#717): kept or
/// not, and how its last attempt went.
#[derive(Debug, Clone, Default)]
pub struct CachedBoard {
    /// The board and how old it is, when the host keeps one.
    pub board: Option<(Arc<Board>, Duration)>,
    /// How long it took to compute last time, when it was computed before.
    pub took: Option<Duration>,
    /// Why the last attempt gave no whole board, when it did not (D-313).
    pub failed: Option<crate::UnreadReason>,
}

/// The input of `portfolio.get`: none, the rows are the caller's projects.
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct GetInput {}

/// The window of the portfolio's Outcomes (#953, D-149): the last 7 days,
/// rolling, like the digest's week, whatever the board's own window.
pub const OUTCOMES_WINDOW: &str = "last 7 days";

/// The board's Outcomes in compact form (#616), over the last 7 days
/// whatever the board's window (#953, D-149): right after a deploy, the
/// release window holds almost nothing, and the row read ~0 for an app in
/// regular use.
#[derive(Debug, Clone, Default, PartialEq, Serialize)]
pub struct Outcomes {
    /// The window the numbers cover: [`OUTCOMES_WINDOW`] (retention keeps
    /// the churn window of the Churn page).
    pub window: String,
    /// Whom `reach`, `visitors` and `retention` stand for, when some users
    /// are measured anonymously (D-322): the first two are then of an
    /// average day.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub population: Option<crate::population::Population>,
    /// Reach: the users of the last 7 days. Users are the people
    /// identified, unless the project never identified anyone (#950,
    /// D-150). 0 only when nobody came.
    pub reach: i64,
    /// All visitors: everyone who came in the last 30 days (not 7: the
    /// board counts anonymous visitors over 30 days only), logged in or
    /// not, the identified users (MAU) plus the anonymous visitors (#950,
    /// D-150).
    pub visitors: i64,
    /// Sessions of the last 7 days, what value and quality are rates of.
    pub sessions: i64,
    /// Value (D-165): the task completion rate, else the share of
    /// sessions with a completed task (`value_is_completion` says which);
    /// none without a session (see `not_enough_data`) or a task started.
    /// `sessions` says how much it rests on.
    pub value: Option<f64>,
    /// Whether `value` is the task completion rate.
    pub value_is_completion: bool,
    /// Retention: the churn rate (share of users who left).
    pub retention: Option<f64>,
    /// Quality: the share of sessions with an error; none without a
    /// session (see `not_enough_data`).
    pub quality: Option<f64>,
    /// Speed: LCP at p75 over the last 7 days, in milliseconds; none
    /// without a sample.
    pub speed_ms: Option<f64>,
    /// Why value and quality are none: no session in the window.
    pub not_enough_data: Option<String>,
    /// How people feel (#1120): the mood check's net score with its range
    /// over the same 7 days, the board's own (D-178); none when the app
    /// never asked.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub mood: Option<crate::mood_score::MoodScore>,
}

impl Outcomes {
    /// The portfolio's numbers from a board: its fixed 7-day blocks (users
    /// of the last 7 days, the 7-day sessions, Web Vitals), never the
    /// release window's.
    #[must_use]
    pub fn of(b: &Board) -> Self {
        let s = b.sessions_7d.as_ref().unwrap_or(&b.sessions);
        let any = s.count > 0;
        let not_enough_data =
            (!any).then(|| format!("not enough data: no session in the {OUTCOMES_WINDOW}"));
        Self {
            window: OUTCOMES_WINDOW.to_owned(),
            population: b.population.clone(),
            reach: b.users.wau,
            visitors: b.users.all_visitors(),
            sessions: s.count,
            value: s.value.rate.filter(|_| any),
            value_is_completion: s.value.completion,
            retention: b.churn.as_ref().and_then(crate::churn::ChurnLine::rate),
            quality: any.then_some(s.error_rate),
            speed_ms: b
                .vitals
                .iter()
                .find(|v| v.name == "LCP" && v.samples > 0)
                .map(|v| v.p75),
            not_enough_data,
            // Over the same 7 days as the sessions.
            mood: match b.sessions_7d {
                Some(_) => b.mood_7d.clone(),
                None => b.mood.clone(),
            },
        }
    }
}

/// The newest production release and what its finding concludes.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct ReleaseLine {
    /// Release name; none when there is no release with traffic lately.
    pub release: Option<String>,
    /// The finding's conclusion (`healthy`, `regressed`, `mixed`,
    /// `not_enough_evidence`), `not_analysed` (nobody concluded yet,
    /// #1145), `none` (no release) or `not_compared` (it could not be read
    /// now).
    pub verdict: String,
    /// The finding's reason, who wrote it and when.
    pub reason: Option<String>,
}

impl ReleaseLine {
    /// The release `l`, with its open finding among `a`: the kept board was
    /// computed before it may have been recorded.
    fn of(a: &Analysed, l: &LatestRelease) -> Self {
        match l {
            LatestRelease::NoRelease => Self {
                release: None,
                verdict: "none".into(),
                reason: None,
            },
            LatestRelease::Unavailable { .. } => Self {
                release: None,
                verdict: "not_compared".into(),
                reason: None,
            },
            LatestRelease::Compared(r) => {
                let found = findings::on(
                    &a.findings,
                    findings::Kind::Release,
                    &r.release,
                    &r.environment,
                );
                Self {
                    release: Some(r.release.clone()),
                    verdict: found.map_or_else(
                        || "not_analysed".to_owned(),
                        |f| f.latest.said.conclusion.clone(),
                    ),
                    reason: found.map(|f| format!("{} ({})", f.latest.said.reason, f.byline())),
                }
            }
        }
    }
}

/// One project of the portfolio.
#[derive(Debug, Clone, Serialize)]
pub struct Row {
    /// Project id.
    pub project: String,
    /// Display name.
    pub name: String,
    /// Its board: `/p/{id}`.
    pub board_url: String,
    /// The board is not kept yet: it is being computed, nothing was
    /// computed for this row.
    pub computing: bool,
    /// How old the board read is, in seconds.
    pub board_age_secs: Option<u64>,
    /// How old its visitors of the last 30 days are, in seconds, when they
    /// were counted before the board, over a minute ago (D-266).
    #[serde(skip_serializing_if = "Option::is_none")]
    pub visitors_age_secs: Option<u64>,
    /// How long the board took to compute last time, in seconds (rounded
    /// up), when it was computed before.
    pub last_compute_secs: Option<u64>,
    /// Why the last attempt to compute the board did not give a whole one
    /// (D-313). The numbers of the row, if any, are from before it.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub board_failed: Option<crate::UnreadReason>,
    /// The Outcomes over the last 7 days (#953), when the board is kept.
    pub outcomes: Option<Outcomes>,
    /// The newest production release, when the board is kept.
    pub latest_release: Option<ReleaseLine>,
    /// Goals missed at their deadline (last hourly snapshot).
    pub goals_missed: usize,
    /// The first goal missed: its line and status.
    pub worst_goal: Option<(String, String)>,
    /// Why the goals could not be read, when they could not.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub goals_unavailable: Option<String>,
    /// Open incidents.
    pub open_incidents: usize,
    /// The open finding on production that comes first: the highest
    /// priority its author gave, then the latest (#1148). Read even while
    /// the board is computed.
    pub finding: Option<Finding>,
    /// Open findings on production.
    pub open_findings: usize,
    /// When the app was last analysed, and by whom; none when nobody did.
    pub last_analysis: Option<LastAnalysis>,
    /// Why the findings could not be read, when they could not.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub findings_unavailable: Option<String>,
}

impl Row {
    /// The order key: the priority of its first finding, then activity.
    fn rank(&self) -> (u8, i64) {
        let priority = self
            .finding
            .as_ref()
            .and_then(|f| f.latest.said.priority)
            .map_or(u8::MAX, |p| p as u8);
        let reach = self.outcomes.as_ref().map_or(0, |o| o.reach);
        (priority, -reach)
    }
}

/// The portfolio: the caller's projects ([`order`]).
#[derive(Debug, Clone, Default, Serialize)]
pub struct Portfolio {
    /// One row per project.
    pub projects: Vec<Row>,
}

/// Order rows: by the highest priority the author of an open finding
/// gave, then by activity (reach), then by name.
pub fn order(rows: &mut [Row]) {
    rows.sort_by(|a, b| a.rank().cmp(&b.rank()).then_with(|| a.name.cmp(&b.name)));
}

fn secs(d: Duration) -> u64 {
    d.as_millis().div_ceil(1000).try_into().unwrap_or(u64::MAX)
}

/// One project's row from what the host already has. `tz` is the timezone
/// of the kept board.
pub fn row(
    meta: &openlens_meta::Meta,
    p: &openlens_meta::Project,
    cached: &CachedBoard,
    tz: &str,
) -> Row {
    let (goals, goals_unavailable) = match super::goals::snapshot(meta, &p.id) {
        Ok((_, goals)) => (goals, None),
        Err(e) => (Vec::new(), Some(e.to_string())),
    };
    let missed: Vec<&(String, String)> = goals.iter().filter(|g| g.1 == "missed").collect();
    let worst = missed.first().map(|g| (*g).clone());
    let incidents = super::alerts::status(meta, &p.id).open.len();
    let board = cached.board.as_ref();
    let mut a = analysed::read(meta, &p.id, PRODUCTION);
    if let Some((b, _)) = board {
        a.set_changed(&b.newest_releases, PRODUCTION, tz);
    }
    let visitors_age = board
        .and_then(|(b, _)| b.long_computed_at)
        .map(|at| chrono::Utc::now().signed_duration_since(at).num_seconds());
    Row {
        project: p.id.clone(),
        name: p.name.clone(),
        board_url: format!("/p/{}", p.id),
        computing: board.is_none(),
        board_age_secs: board.map(|(_, age)| age.as_secs()),
        visitors_age_secs: visitors_age
            .filter(|s| *s >= 60)
            .and_then(|s| u64::try_from(s).ok()),
        last_compute_secs: cached.took.map(secs),
        board_failed: cached.failed,
        outcomes: board.map(|(b, _)| Outcomes::of(b)),
        latest_release: board
            .and_then(|(b, _)| b.latest_release.as_ref())
            .map(|l| ReleaseLine::of(&a, l)),
        goals_missed: missed.len(),
        worst_goal: worst,
        goals_unavailable,
        open_incidents: incidents,
        open_findings: a.findings.len(),
        finding: a.findings.into_iter().next(),
        last_analysis: a.last_analysis,
        findings_unavailable: a.unavailable,
    }
}

/// `portfolio.get`: the caller's projects, ordered.
pub struct Get;

impl Command for Get {
    const NAME: &'static str = "portfolio.get";
    // Anyone signed in: the rows are only the projects they may see.
    const ACCESS: Access = Access::Signed;
    type Input = GetInput;
    type Output = Portfolio;

    async fn run<H: Host>(host: &H, caller: &Caller, _: GetInput) -> Result<Portfolio, Error> {
        let projects = host
            .meta()
            .projects()
            .map_err(|e| Error::Storage(e.to_string()))?;
        let mut rows = Vec::new();
        for p in projects.iter().filter(|p| caller.may_see(&p.id)) {
            let cached = host.cached_board(p, caller.tz.as_deref()).await;
            let tz = caller.tz.as_deref().unwrap_or("UTC");
            rows.push(row(host.meta(), p, &cached, tz));
        }
        order(&mut rows);
        Ok(Portfolio { projects: rows })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    use crate::analysed::tests::on_feature;
    use crate::findings::Priority;

    /// A project with `reach` users and, when given, an open finding.
    fn r(name: &str, reach: i64, finding: Option<Finding>) -> Row {
        Row {
            project: name.into(),
            name: name.into(),
            board_url: format!("/p/{name}"),
            computing: false,
            board_age_secs: Some(1),
            visitors_age_secs: None,
            last_compute_secs: Some(1),
            board_failed: None,
            outcomes: Some(Outcomes {
                reach,
                ..Outcomes::default()
            }),
            latest_release: None,
            goals_missed: 0,
            worst_goal: None,
            goals_unavailable: None,
            open_incidents: 0,
            open_findings: usize::from(finding.is_some()),
            finding,
            last_analysis: None,
            findings_unavailable: None,
        }
    }

    /// D-266: a row says how old its visitors are when they were counted
    /// before its board, over a minute ago.
    #[test]
    fn a_row_dates_visitors_counted_before_its_board() {
        let meta = openlens_meta::Meta::in_memory().unwrap();
        let p = meta.create_project("Shop", None).unwrap();
        let age = |secs: Option<i64>| {
            let counted = secs.map(|s| chrono::Utc::now() - chrono::Duration::seconds(s));
            let board = Board {
                long_computed_at: counted,
                ..Board::default()
            };
            let cached = CachedBoard {
                board: Some((std::sync::Arc::new(board), Duration::ZERO)),
                took: None,
                failed: None,
            };
            row(&meta, &p, &cached, "UTC").visitors_age_secs
        };
        assert_eq!((age(None), age(Some(20))), (None, None));
        assert!(age(Some(600)).is_some_and(|s| s >= 600));
    }

    #[test]
    fn the_author_s_priority_comes_first_then_activity() {
        let found = |p| Some(on_feature("export", "painful", p));
        let mut rows = vec![
            r("quiet", 5, None),
            r("busy", 900, None),
            r("noted", 10, found(None)),
            r("low", 1, found(Some(Priority::Low))),
            r("high", 1, found(Some(Priority::High))),
        ];
        // Goals missed or incidents open are shown, and move nothing.
        rows[0].goals_missed = 3;
        rows[0].open_incidents = 2;
        order(&mut rows);
        let names: Vec<&str> = rows.iter().map(|r| r.name.as_str()).collect();
        assert_eq!(names, ["high", "low", "busy", "noted", "quiet"]);
    }
}
