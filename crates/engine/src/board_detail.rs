//! The parts of the board its home page does not show (#1198, D-263): the
//! comparisons, retention and returning users, the releases table, the
//! journeys, the declared funnels, the task times, the users per role and
//! feature, and why a Web Vital is not good. They took half of a board's
//! time, so a board is computed without them, and they are computed when a
//! page, the API, Ask, a ticket or an agent asks for the whole board
//! ([`FullBoard`]).
//!
//! The type says which board a caller holds: [`Board`] has no field for
//! these parts, so one that was not computed never reads as "nothing
//! there".

use super::*;
use crate::ranges::Range;

/// What the home page of the board does not show.
#[derive(Debug, Clone, Default, Serialize)]
pub struct Detail {
    /// The vitals that are not good, explained: worst pages and what to do.
    pub vitals_why: Vec<VitalReport>,
    /// Weekly retention cohorts (first-seen week × weeks later).
    pub retention: Vec<RetentionRow>,
    /// The retention line (#619): week-N return of the oldest and newest
    /// complete cohorts of `retention`, and which way it went.
    pub retention_trend: Option<RetentionTrend>,
    /// Task durations per declared feature with a success event.
    pub task_times: Vec<TaskTime>,
    /// Distinct users per (role, feature) over the board's window (30 days
    /// without one), ignoring the role filter.
    pub role_features: Vec<(String, String, i64)>,
    /// Latest releases, newest first, with their numbers over 90 days.
    pub releases: Vec<ReleaseRow>,
    /// Every comparison made with the board, for `insights` and
    /// `tickets.draft` (#1149, D-218).
    #[serde(skip)]
    pub compared: candidates::Compared,
    /// How many people retention can be judged on.
    pub readiness: Readiness,
    /// Frequent paths into each feature's success event.
    pub journeys: Vec<Journey>,
    /// Funnels from the feature map's declared steps.
    pub funnels: Vec<Funnel>,
    /// Users back in the last 30 days after being inactive for longer than
    /// the churn window: [`Users::resurrected`] of the whole board.
    #[serde(skip)]
    pub resurrected: i64,
}

/// The whole board: what its home page shows, [`Aside`] and [`Detail`]. As
/// JSON, one object with the fields of all (`GET /api/projects/{id}/board`).
#[derive(Debug, Clone, Default, Serialize)]
pub struct FullBoard {
    /// What the home page shows.
    #[serde(flatten)]
    pub home: Board,
    /// The blocks that other pages show.
    #[serde(flatten)]
    pub aside: Aside,
    /// The rest.
    #[serde(flatten)]
    pub detail: Detail,
}

impl FullBoard {
    /// The whole board of `home` and the parts computed for it.
    #[must_use]
    pub fn of(home: Board, aside: Aside, detail: Detail) -> Self {
        let WithAside { mut home, aside } = WithAside::of(home, aside);
        home.users.resurrected = Some(detail.resurrected);
        Self {
            home,
            aside,
            detail,
        }
    }
}

impl std::ops::Deref for FullBoard {
    type Target = Board;

    fn deref(&self) -> &Board {
        &self.home
    }
}

/// When a board read its events, and over which window: its parts on
/// demand read the same ones.
#[derive(Debug, Clone, Copy)]
pub struct ReadAt {
    /// The board's clock.
    pub(crate) now: chrono::DateTime<Utc>,
    /// Its window and the one before; none: the fixed windows.
    pub(crate) window: Option<(Span, Span)>,
    /// Whether the project has events of browsing agents.
    pub(crate) agents: bool,
}

/// The [`Detail`] of the board `home`: `home` and `aside` are those of the
/// same project, filters and map.
///
/// # Errors
/// A failed query, or a filter that is not acceptable.
pub async fn board_detail(
    q: &QueryEngine,
    project: &str,
    f: &Filters,
    map: Option<(&FeatureMap, i64)>,
    home: &Board,
    aside: &Aside,
) -> Result<Detail> {
    let q = &q.with_params(&f.params()?);
    let (m, version) = (map.map(|(m, _)| m), map.map(|(_, v)| v));
    let (now, window) = home
        .read
        .map_or_else(|| (Utc::now(), None), |r| (r.now, r.window));
    let period = window.map_or_else(|| Span::days(30), |(current, _)| current);
    let churn = m.map_or(14, |m| i64::from(m.churn_days()));
    let returns = tasks::days_for_returns(churn);
    // As far back as the 90 days of the comparisons, the window, or a churn
    // window over two months.
    let back = (period.start / 86_400 + 2).max(returns);
    let (rolled_people, rolled_sessions, rolled_features) = futures::try_join!(
        board_people::rolled_days_back(q, project, "person_day", version, now, back),
        board_people::rolled_days(q, project, "session_day", version, now),
        board_people::rolled_days(q, project, "session_feature_day", version, now),
    )?;
    let src = source(m);
    let role = role_of(m);
    // Completed tasks are success events when the map declares them;
    // without a map, every feature use counts.
    let success = board_sessions::success_features(m, None)?;
    let task = board_sessions::task_of(success.as_ref());
    let people = board_people::People {
        src: &src,
        role: role.clone(),
        task,
        rolled: rolled_people,
        now,
    };
    let sessions = board_sessions::SessionRows::of(
        &src,
        role,
        success.as_ref(),
        (rolled_sessions, rolled_features),
        now,
    );
    let any_role = Filters {
        role: None,
        ..f.clone()
    };
    let any_release = Filters {
        release: None,
        ..f.clone()
    };
    // The comparisons read the same rows as the board's blocks, over their
    // own fixed windows (#452, D-059).
    let rows = insights::ComparedRows {
        people90: people.rows(f, 90)?,
        people30: people.rows(f, 30)?,
        roles30: people.rows(&any_role, 30)?,
        sessions90: sessions.rows(&any_release, Span::days(90))?,
    };
    let role_features_sql = format!(
        "SELECT role, feature, {} AS users FROM {} \
         WHERE role IS NOT NULL AND feature IS NOT NULL AND {USER} GROUP BY role, feature",
        crate::population::people_over("day", period),
        people.rows_in(&any_role, period)?
    );
    let successes = successes(m);
    let funnel_defs: Vec<(String, Vec<String>)> = m
        .map(|m| {
            m.features
                .iter()
                .filter(|x| !x.steps.is_empty())
                .map(|x| {
                    let mut steps = x.steps.clone();
                    if let Some(s) = &x.success
                        && steps.last() != Some(s)
                    {
                        steps.push(s.clone());
                    }
                    (x.key.clone(), steps)
                })
                .collect()
        })
        .unwrap_or_default();
    let away = people.rows(&tasks::wherever(f), returns)?;
    let conversion = aside.plans.as_ref().and_then(|p| p.conversion.as_ref());
    let (
        (readiness, mut compared),
        journeys,
        funnels,
        task_times,
        resurrected,
        retention,
        converted,
        role_features,
        releases,
        vitals_why,
    ) = futures::try_join!(
        insights::compute(q, project, &rows, f, churn, &successes),
        paths_to_success(q, project, f, map),
        insights::funnels(q, project, &src, f, &funnel_defs),
        tasks::task_times(q, project, m, f, &successes),
        tasks::resurrected(q, project, &away, f, churn),
        tasks::retention(q, project, &rows.people90, f),
        // Who converts (#1149): nothing without plans in the map.
        crate::plans::converted(q, project, f, m, &rows.people90, conversion),
        async { Ok::<_, EngineError>(q.sql(project, &role_features_sql).await?.rows) },
        sessions.releases(q, project, f),
        vitals_why(q, project, &src, f, &home.vitals),
    )?;
    // Every comparison made, for `insights` (#1149).
    compared.extend(converted);
    compared.extend(insights::found::funnel_steps(&funnels));
    compared.extend(insights::found::flags(&aside.flag_cohorts));
    compared.extend(insights::found::vitals(&home.vitals));
    Ok(Detail {
        vitals_why,
        retention_trend: tasks::retention_trend(&retention),
        retention,
        task_times,
        role_features: role_features
            .iter()
            .filter_map(|r| Some((text(r, "role")?, text(r, "feature")?, int(r, "users"))))
            .collect(),
        releases: releases.iter().map(release_row).collect(),
        compared: candidates::Compared::of(compared),
        readiness,
        journeys,
        funnels,
        resurrected,
    })
}

/// The canonical role of a raw `role`: the map's lookup, or `role`.
pub(crate) fn role_of(m: Option<&FeatureMap>) -> String {
    m.map_or_else(|| "role".to_owned(), |m| lookups(m).0)
}

/// The features of the map with a success event, and that event.
fn successes(m: Option<&FeatureMap>) -> Vec<(String, String)> {
    m.map(|m| {
        m.features
            .iter()
            .filter_map(|x| Some((x.key.clone(), x.success.clone()?)))
            .collect()
    })
    .unwrap_or_default()
}

/// A row of the releases table from its query's.
fn release_row(r: &Map<String, Value>) -> ReleaseRow {
    ReleaseRow {
        release: text(r, "release").unwrap_or_default(),
        first_seen: text(r, "first_seen").unwrap_or_default(),
        users: int(r, "users"),
        all_visitors: int(r, "visitors"),
        sessions: int(r, "sessions"),
        error_rate: float(r, "error_rate"),
        error_rate_range: Range::of_share(float(r, "error_rate"), int(r, "sessions")),
        avg_secs: float(r, "avg_secs"),
        bounce_rate: float(r, "bounce_rate"),
        bounce_rate_range: Range::of_share(float(r, "bounce_rate"), int(r, "sessions")),
        tasks_per_session: float(r, "tasks_per_session"),
        value: board_rows::value_of(r),
    }
}

/// Each of `measured` that is not good, with its worst pages when the guide
/// tells what to do about a page.
async fn vitals_why(
    q: &QueryEngine,
    project: &str,
    src: &str,
    f: &Filters,
    measured: &[Vital],
) -> Result<Vec<VitalReport>> {
    if !measured.iter().any(|v| {
        v.rating != "good" && vitals_guide(&v.name).is_some_and(|g| g.pages || g.name == "TTFB")
    }) {
        let none = vital_parts::Attribution::default();
        return Ok(vitals::explain(measured, &[], &none, true));
    }
    let (pages, attr) = futures::try_join!(
        vitals::pages(q, project, src, f),
        vital_parts::attribution(q, project, src, f)
    )?;
    Ok(vitals::explain(measured, &pages, &attr, true))
}

/// The weekly retention cohorts alone, as the whole board gives them: for
/// the Retention page, from the scan of the people that its other blocks
/// share (D-328).
///
/// # Errors
/// A failed query, or a filter that is not acceptable.
pub async fn retention_cohorts(
    q: &QueryEngine,
    project: &str,
    f: &Filters,
    map: Option<(&FeatureMap, i64)>,
) -> Result<Vec<RetentionRow>> {
    let map = map.map(|(m, _)| m);
    let people = spans::people(q, project, map, f, spans::BACK).await?;
    Ok(people.cohorts.clone())
}

/// The releases table alone, as the whole board gives it.
///
/// # Errors
/// A failed query, or a filter that is not acceptable.
pub(crate) async fn releases_table(
    q: &QueryEngine,
    project: &str,
    f: &Filters,
    map: Option<(&FeatureMap, i64)>,
) -> Result<Vec<ReleaseRow>> {
    let q = &q.with_params(&f.params()?);
    let (m, version) = (map.map(|(m, _)| m), map.map(|(_, v)| v));
    let now = Utc::now();
    let (rolled, rolled_features) = futures::try_join!(
        board_people::rolled_days(q, project, "session_day", version, now),
        board_people::rolled_days(q, project, "session_feature_day", version, now),
    )?;
    let src = source(m);
    let success = board_sessions::success_features(m, None)?;
    let sessions = board_sessions::SessionRows::of(
        &src,
        role_of(m),
        success.as_ref(),
        (rolled, rolled_features),
        now,
    );
    let rows = sessions.releases(q, project, f).await?;
    Ok(rows.iter().map(release_row).collect())
}

/// The frequent paths into each success event of the map, as the whole
/// board gives them: for the Flows page. None when the map declares no
/// success event.
///
/// # Errors
/// A failed query, or a filter that is not acceptable.
pub async fn paths_to_success(
    q: &QueryEngine,
    project: &str,
    f: &Filters,
    map: Option<(&FeatureMap, i64)>,
) -> Result<Vec<Journey>> {
    let successes = successes(map.map(|(m, _)| m));
    let Some((m, version)) = map.filter(|_| !successes.is_empty()) else {
        return Ok(Vec::new());
    };
    let q = &q.with_params(&f.params()?);
    let now = Utc::now();
    let version = Some(version);
    let (rolled_features, rolled_successes) = futures::try_join!(
        board_people::rolled_days(q, project, "session_feature_day", version, now),
        board_people::rolled_days(q, project, "success_day", version, now),
    )?;
    let (src, role) = (source(Some(m)), lookups(m).0);
    // Only the people who reached a success: `firsts` is the journeys
    // query's own table (#748).
    let rows = board_sessions::feature_rows_of(
        &src,
        &role,
        &rolled_features,
        now,
        f,
        30,
        Some("SELECT distinct_id FROM firsts"),
    )?;
    let firsts = board_success::SuccessRows {
        src: &src,
        role,
        rolled: rolled_successes,
        now,
    };
    insights::journeys(q, project, &firsts, &rows, f, &successes).await
}

#[cfg(test)]
mod tests {
    use super::*;

    fn json(board: &impl Serialize) -> Map<String, Value> {
        match serde_json::to_value(board).unwrap() {
            Value::Object(keys) => keys,
            other => panic!("not an object: {other}"),
        }
    }

    /// The whole board gives the keys it always gave (#1198). Its home page
    /// alone has none for the parts: nobody reads them there as empty.
    #[test]
    fn the_parts_have_their_keys_in_the_whole_board_only() {
        let home = json(&Board::default());
        let (aside, detail) = (Aside::default(), Detail::default());
        let whole = json(&FullBoard::of(Board::default(), aside, detail));
        for part in [
            "vitals_why",
            "retention",
            "retention_trend",
            "task_times",
            "role_features",
            "releases",
            "readiness",
            "journeys",
            "funnels",
            "flag_cohorts",
        ] {
            assert!(whole.contains_key(part), "{part} left the whole board");
            assert!(!home.contains_key(part), "{part} looks read, and empty");
        }
        assert!(home.keys().all(|k| whole.contains_key(k)));
        assert!(whole["users"]["resurrected"].is_i64());
        assert!(home["users"].get("resurrected").is_none());
    }

    /// The keys of `GET /api/projects/{id}/board` when there is nothing to
    /// say: those it had before its blocks were read apart (#1318), whatever
    /// part of the board holds them. The others come with their numbers.
    #[test]
    fn the_whole_board_keeps_its_keys() {
        let whole = json(&FullBoard::default());
        let mut keys: Vec<&str> = whole.keys().map(String::as_str).collect();
        let mut wanted = vec![
            "audience",
            "filters",
            "total_events",
            "users",
            "sessions",
            "dau_series",
            "vitals",
            "features",
            "roles",
            "churn",
            "analysed",
            "environments",
            "role_gaps",
            "map_version",
            "window",
            "unavailable_days",
            "flag_cohorts",
            "vitals_why",
            "retention",
            "retention_trend",
            "task_times",
            "role_features",
            "releases",
            "readiness",
            "journeys",
            "funnels",
        ];
        keys.sort_unstable();
        wanted.sort_unstable();
        assert_eq!(keys, wanted);
        let mut full = FullBoard::default();
        full.aside.plans = Some(plans::PlanMoves::default());
        full.aside.visitors = Some(visitors::Visitors::default());
        full.aside.agent_visitors = Some(agent_visitors::AgentVisitors::default());
        let full = json(&full);
        for key in ["plans", "visitors", "agent_visitors"] {
            assert!(full[key].is_object(), "{key}");
        }
    }
}
