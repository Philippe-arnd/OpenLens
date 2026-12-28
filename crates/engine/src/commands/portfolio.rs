//! The portfolio (#717, D-118): one row per project the caller may see,
//! for a PM who runs several apps on one OpenLens. Each row reads what is
//! already there: the project's default board as the host keeps it (never
//! computed for this command: a project whose board is not kept yet says
//! *computing*, with the last compute time, like D-073), the last hourly
//! goals snapshot and the open incidents. Rows are ordered by what needs
//! attention (a regressed release, goals off track, open incidents), then
//! by activity. The top insight is the first card `insights` lists
//! (#1012): the kept board's ranked cards and the friction cards, read
//! from the frictions each recording keeps once derived.

use std::sync::Arc;
use std::time::Duration;

use serde::{Deserialize, Serialize};

use super::{Access, Caller, Command, Error, Host};
use crate::Board;
use crate::board_verdict::LatestRelease;
use crate::findings;

/// The default board of a project as the host keeps it (#717): kept or
/// not, and how long it took to compute last time.
#[derive(Debug, Clone, Default)]
pub struct CachedBoard {
    /// The board and how old it is, when the host keeps one.
    pub board: Option<(Arc<Board>, Duration)>,
    /// How long it took to compute last time, when it was computed before.
    pub took: Option<Duration>,
}

/// The input of `portfolio.get`: none, the rows are the caller's projects.
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct GetInput {}

/// The window of the portfolio's Outcomes (#953, D-149): the last 7 days,
/// rolling, like the digest's week, whatever the board's own window.
pub const OUTCOMES_WINDOW: &str = "last 7 days";

/// Fewest sessions in [`OUTCOMES_WINDOW`] before the portfolio gives the
/// rates per session (value, quality) (#953, D-149).
pub const MIN_SESSIONS: i64 = 5;

/// The board's Outcomes in compact form (#616), over the last 7 days
/// whatever the board's window (#953, D-149): right after a deploy, the
/// release window holds almost nothing, and the row read ~0 for an app in
/// regular use.
#[derive(Debug, Clone, Default, PartialEq, Serialize)]
pub struct Outcomes {
    /// The window the numbers cover: [`OUTCOMES_WINDOW`] (retention keeps
    /// the churn window of the Churn page).
    pub window: String,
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
    /// none with fewer than [`MIN_SESSIONS`] sessions (see
    /// `not_enough_data`) or no task started.
    pub value: Option<f64>,
    /// Whether `value` is the task completion rate.
    pub value_is_completion: bool,
    /// Retention: the churn rate (share of users who left).
    pub retention: Option<f64>,
    /// Quality: the share of sessions with an error; none with fewer than
    /// [`MIN_SESSIONS`] sessions (see `not_enough_data`).
    pub quality: Option<f64>,
    /// Speed: LCP at p75 over the last 7 days, in milliseconds; none
    /// without a sample.
    pub speed_ms: Option<f64>,
    /// Why value and quality are none: too few sessions in the window.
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
        let enough = s.count >= MIN_SESSIONS;
        let not_enough_data = (!enough).then(|| match s.count {
            0 => format!("not enough data: no session in the {OUTCOMES_WINDOW}"),
            1 => format!(
                "not enough data: 1 session in the {OUTCOMES_WINDOW} ({MIN_SESSIONS} needed)"
            ),
            n => format!(
                "not enough data: {n} sessions in the {OUTCOMES_WINDOW} ({MIN_SESSIONS} needed)"
            ),
        });
        Self {
            window: OUTCOMES_WINDOW.to_owned(),
            reach: b.users.wau,
            visitors: b.users.mau + b.users.anonymous,
            sessions: s.count,
            value: s.value.rate.filter(|_| enough),
            value_is_completion: s.value.completion,
            retention: b.churn.as_ref().and_then(crate::churn::ChurnLine::rate),
            quality: enough.then_some(s.error_rate),
            speed_ms: b
                .vitals
                .iter()
                .find(|v| v.name == "LCP" && v.samples > 0)
                .map(|v| v.p75),
            not_enough_data,
            mood: b.mood.clone(),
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
    /// The release `l` of `project`, with its open finding: the kept board
    /// was computed before it may have been recorded.
    fn of(meta: &openlens_meta::Meta, project: &str, l: &LatestRelease) -> Self {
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
                let open = findings::open(meta, project).unwrap_or_default();
                let found =
                    findings::on(&open, findings::Kind::Release, &r.release, &r.environment);
                let (conclusion, mut why) = crate::verdict::concluded(found);
                Self {
                    release: Some(r.release.clone()),
                    reason: found.and_then(|_| why.pop()),
                    verdict: conclusion.unwrap_or_else(|| "not_analysed".to_owned()),
                }
            }
        }
    }

    /// Whether its finding says the release regressed.
    #[must_use]
    pub fn regressed(&self) -> bool {
        self.verdict == "regressed"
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
    /// How long the board took to compute last time, in seconds (rounded
    /// up), when it was computed before.
    pub last_compute_secs: Option<u64>,
    /// The Outcomes over the last 7 days (#953), when the board is kept.
    pub outcomes: Option<Outcomes>,
    /// The newest production release, when the board is kept.
    pub latest_release: Option<ReleaseLine>,
    /// Goals at risk (last hourly snapshot).
    pub goals_at_risk: usize,
    /// Goals off track.
    pub goals_off_track: usize,
    /// The worst goal (off track first, else at risk): its line and status.
    pub worst_goal: Option<(String, String)>,
    /// Open incidents.
    pub open_incidents: usize,
    /// The title of the top card `insights` lists (#1012): the board's
    /// ranked cards and the `friction` cards, when the board is kept.
    pub top_insight: Option<String>,
}

impl Row {
    /// The order key: what needs attention first, then activity.
    fn rank(&self) -> (bool, usize, usize, i64) {
        (
            self.latest_release
                .as_ref()
                .is_some_and(ReleaseLine::regressed),
            self.goals_off_track,
            self.open_incidents,
            self.outcomes.as_ref().map_or(0, |o| o.reach),
        )
    }
}

/// The portfolio: the caller's projects, the ones needing attention first.
#[derive(Debug, Clone, Default, Serialize)]
pub struct Portfolio {
    /// One row per project.
    pub projects: Vec<Row>,
}

/// Order rows: a regressed release first, then goals off track, then open
/// incidents, then activity (reach), then by name.
pub fn order(rows: &mut [Row]) {
    rows.sort_by(|a, b| b.rank().cmp(&a.rank()).then_with(|| a.name.cmp(&b.name)));
}

fn secs(d: Duration) -> u64 {
    d.as_millis().div_ceil(1000).try_into().unwrap_or(u64::MAX)
}

/// One project's row from what the host already has, with the title of
/// its top card (`top_insight`: the first card `insights` lists).
pub fn row(
    meta: &openlens_meta::Meta,
    p: &openlens_meta::Project,
    cached: &CachedBoard,
    top_insight: Option<String>,
) -> Row {
    let (_, goals) = super::goals::snapshot(meta, &p.id);
    let off: Vec<&(String, String)> = goals.iter().filter(|g| g.1 == "off track").collect();
    let risk: Vec<&(String, String)> = goals.iter().filter(|g| g.1 == "at risk").collect();
    let worst = off.first().or_else(|| risk.first()).map(|g| (*g).clone());
    let incidents = super::alerts::status(meta, &p.id).open.len();
    let board = cached.board.as_ref();
    Row {
        project: p.id.clone(),
        name: p.name.clone(),
        board_url: format!("/p/{}", p.id),
        computing: board.is_none(),
        board_age_secs: board.map(|(_, age)| age.as_secs()),
        last_compute_secs: cached.took.map(secs),
        outcomes: board.map(|(b, _)| Outcomes::of(b)),
        latest_release: board
            .and_then(|(b, _)| b.latest_release.as_ref())
            .map(|l| ReleaseLine::of(meta, &p.id, l)),
        goals_at_risk: risk.len(),
        goals_off_track: off.len(),
        worst_goal: worst,
        open_incidents: incidents,
        top_insight: board.and(top_insight),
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
            // The first card `insights` lists (#1012), friction cards
            // included; the board's top ranked card when the frictions
            // cannot be computed. Only for a kept board: nothing else.
            let top = match cached.board.as_ref() {
                Some((b, _)) => super::views::ranked_cards(host, p, b, None)
                    .await
                    .into_iter()
                    .next()
                    .map(|c| c.title),
                None => None,
            };
            rows.push(row(host.meta(), p, &cached, top));
        }
        order(&mut rows);
        Ok(Portfolio { projects: rows })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn r(name: &str, verdict: &str, off: usize, incidents: usize, reach: i64) -> Row {
        Row {
            project: name.into(),
            name: name.into(),
            board_url: format!("/p/{name}"),
            computing: false,
            board_age_secs: Some(1),
            last_compute_secs: Some(1),
            outcomes: Some(Outcomes {
                reach,
                ..Outcomes::default()
            }),
            latest_release: Some(ReleaseLine {
                release: Some("1.0".into()),
                verdict: verdict.into(),
                reason: None,
            }),
            goals_at_risk: 0,
            goals_off_track: off,
            worst_goal: None,
            open_incidents: incidents,
            top_insight: None,
        }
    }

    #[test]
    fn a_regressed_project_comes_first_then_goals_then_incidents_then_activity() {
        let mut rows = vec![
            r("busy", "healthy", 0, 0, 900),
            r("incident", "healthy", 0, 2, 10),
            r("goals", "healthy", 1, 0, 10),
            r("regressed", "regressed", 0, 0, 1),
            r("quiet", "healthy", 0, 0, 5),
        ];
        order(&mut rows);
        let names: Vec<&str> = rows.iter().map(|r| r.name.as_str()).collect();
        assert_eq!(names, ["regressed", "goals", "incident", "busy", "quiet"]);
    }
}
