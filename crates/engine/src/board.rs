//! The board (#452): the numbers of every block, and the filter bar's
//! options. No block reads a projection held in memory (#502, D-051): the
//! people, sessions and releases blocks combine the daily rollups of
//! closed days with the events of the other days (D-040, D-047); success
//! events and Web Vitals are event-filtered scans of 30 and 7 days. The
//! insight cards, retention and resurrected users read the same people and
//! session rows, and journeys `session_feature_day` with the first success
//! from an event-filtered scan (#452, D-059); task times, flag cohorts and
//! funnels read their own window of days from the files.
//!
//! The period blocks (sessions, tasks, errors, the daily active series,
//! features, roles, role × feature and success events) read 7, 14 or 30
//! days, or, on the board pages, the last 7 days and the 7 before (#1030,
//! D-161, [`board_window`]), or a date range or past release (#513,
//! D-060).

use super::*;
use crate::ranges::Range;

/// What the filter bar of a page needs, without the board (#329): the
/// environments, the roles (with the unmatched ones apart, as on the
/// board) and the latest releases. The Errors, Pages and Events pages call
/// this instead of computing the whole board.
pub async fn filter_options(
    q: &QueryEngine,
    project: &str,
    f: &Filters,
    map: Option<&FeatureMap>,
) -> Result<Board> {
    let q = &q.with_params(&f.params()?);
    let src = source(map);
    let roles_sql = format!(
        "SELECT role, {USERS} AS users FROM {src} WHERE {} \
         GROUP BY role ORDER BY users DESC LIMIT 12",
        Filters {
            role: None,
            ..f.clone()
        }
        .clause(30)?
    );
    // The latest releases over 90 days: closed days with `person_day`
    // rows come from the rollup (#748), the rest from the events. With a
    // role filter, the rollup's raw roles would need the map in force, so
    // the events are read.
    let any_release = Filters {
        release: None,
        ..f.clone()
    };
    let now = chrono::Utc::now();
    let rolled = if any_release.role.is_none() {
        crate::releases::rolled_days(q, project, now).await?
    } else {
        Vec::new()
    };
    let (skip, from_rollup) =
        board_people::split_span(&rolled, now, Span::days(90), &any_release, "role");
    let w = any_release.clause_at(90, now)?;
    let releases_sql = match from_rollup {
        None => format!(
            "SELECT release, CAST(min(timestamp) AS VARCHAR) AS first_seen, \
             {USERS} AS users, count(DISTINCT CASE WHEN {NOT_SERVER} THEN distinct_id END) AS visitors \
             FROM {src} WHERE {w} AND release IS NOT NULL \
             GROUP BY release ORDER BY min(timestamp) DESC LIMIT 5"
        ),
        Some(r) => format!(
            "SELECT release, CAST(min(first) AS VARCHAR) AS first_seen, \
             {USERS} AS users, count(DISTINCT CASE WHEN {NOT_SERVER} THEN distinct_id END) AS visitors FROM \
             (SELECT release, distinct_id, min(timestamp) AS first FROM {src} \
              WHERE {w}{skip} AND release IS NOT NULL GROUP BY release, distinct_id \
              UNION ALL SELECT release, person AS distinct_id, first_ts AS first FROM person_day \
              WHERE {r} AND release IS NOT NULL) AS r \
             GROUP BY release ORDER BY min(first) DESC LIMIT 5"
        ),
    };
    let (roles, releases, stored) = futures::join!(
        q.sql(project, &roles_sql),
        q.sql(project, &releases_sql),
        q.raw_summary(project),
    );
    let mut b = Board {
        filters: Some(f.clone()),
        ..Board::default()
    };
    b.set_roles(&roles?.rows);
    b.releases = releases?
        .rows
        .iter()
        .map(|r| ReleaseRow {
            release: text(r, "release").unwrap_or_default(),
            first_seen: text(r, "first_seen").unwrap_or_default(),
            users: int(r, "users"),
            all_visitors: int(r, "visitors"),
            ..ReleaseRow::default()
        })
        .collect();
    b.environments = stored?.environments;
    Ok(b)
}

/// Compute the board for a project, with its feature map when it has one.
/// Queries run concurrently.
pub async fn board(
    q: &QueryEngine,
    project: &str,
    f: &Filters,
    map: Option<(&FeatureMap, i64)>,
) -> Result<Board> {
    board_reusing(q, project, f, map, None).await
}

/// [`board`], with the period blocks `kept` from an earlier board of the
/// same filters and map over the same closed days (#516, D-064): they are
/// not read again, every other block is.
pub async fn board_reusing(
    q: &QueryEngine,
    project: &str,
    f: &Filters,
    map: Option<(&FeatureMap, i64)>,
    kept: Option<&board_kept::PeriodBlocks>,
) -> Result<Board> {
    let q = &q.with_params(&f.params()?);
    let reuse = kept.is_some();
    // Every query reads the events with roles and features resolved from
    // the map, cut to its own window of days (partition pruning on
    // `date`), and only the columns it names: no 90-day copy is held in
    // memory (#502, D-051). Web Vitals are a 7-day scan of `$vital` rows
    // and their typed columns (#449), success events a 30-day scan of the
    // declared success events.
    let src = source(map.map(|(m, _)| m));
    let anyone = any_person(q, project).await?;
    // The people blocks read `person_day` for the closed days rolled up
    // with the map in force, the events for the rest (#492, D-040).
    // The sessions block and the releases table do the same with
    // `session_day` (#498, D-047).
    let now = chrono::Utc::now();
    // The board pages read their period blocks over the last 7 days
    // (D-161), or a date range or past release they ask for (D-060); a
    // board filtered on one release already reads that release, and keeps
    // the fixed windows, as every other caller.
    let win = board_window::resolve(q, project, f, now).await?;
    // The comparison reaches twice the window back (more for a range in
    // the past).
    let back = win
        .as_ref()
        .map_or(90, |w| w.previous.start / 86_400 + 2)
        .max(90);
    let version = map.map(|(_, v)| v);
    // Journeys read `session_feature_day` the same way (#452, D-059), and
    // success events (the block, the first success of each journey)
    // `success_day` (D-062).
    let (rolled_people, rolled_sessions, rolled_features, rolled_successes) = futures::try_join!(
        board_people::rolled_days_back(q, project, "person_day", version, now, back),
        board_people::rolled_days_back(q, project, "session_day", version, now, back),
        board_people::rolled_days_back(q, project, "session_feature_day", version, now, back),
        board_people::rolled_days_back(q, project, "success_day", version, now, back),
    )?;
    // A day with neither its events nor rollups made with the map in
    // force counts nobody: the board names it (#489, D-070).
    let unavailable = crate::unavailable::days(
        q,
        project,
        (now - Duration::days(back - 1)).date_naive(),
        &[&rolled_people, &rolled_sessions, &rolled_successes],
        now,
    )
    .await?;
    // A date range or a past release says what it read (D-061).
    let costed = match &win {
        Some(w) if !reuse && matches!(f.window, Window::Range { .. } | Window::Since { .. }) => {
            let sessions: std::collections::BTreeSet<_> = rolled_sessions.iter().collect();
            let rolled: std::collections::BTreeSet<chrono::NaiveDate> = rolled_people
                .iter()
                .filter(|d| sessions.contains(d))
                .copied()
                .collect();
            let first = (now - Duration::seconds(w.previous.start)).date_naive();
            Some((rolled, first))
        }
        _ => None,
    };
    // The server side (#623): the window and the one before, or the
    // Quality tile's 7 days.
    let server_spans = crate::board_backend::spans(win.as_ref().map(|w| (w.current, w.previous)));
    // A period block's span: its fixed days, or the board's window.
    let span = |days: i64| win.as_ref().map_or(Span::days(days), |w| w.current);
    let clause = |days: i64| match &win {
        Some(w) => f.clause_span(w.current, now),
        None => f.clause(days),
    };
    let role = map.map_or_else(|| "role".to_owned(), |(m, _)| lookups(m).0);
    // Completed tasks are success events when the map declares them;
    // without a map, every feature use counts.
    let successes: Vec<&str> = map
        .map(|(m, _)| {
            m.features
                .iter()
                .filter_map(|x| x.success.as_deref())
                .collect()
        })
        .unwrap_or_default();
    let success_list = successes
        .iter()
        .map(|e| lit(e))
        .collect::<Result<Vec<_>>>()?
        .join(", ");
    let task = if successes.is_empty() {
        "feature IS NOT NULL".to_owned()
    } else {
        format!("event IN ({success_list})")
    };
    let people = board_people::People {
        src: &src,
        role: role.clone(),
        task: &task,
        rolled: rolled_people,
        now,
    };
    // Only the people who reached a success: `firsts` is the journeys
    // query's own table (#748).
    let journey_rows = board_sessions::feature_rows_of(
        &src,
        &role,
        &rolled_features,
        now,
        f,
        30,
        Some("SELECT distinct_id FROM firsts"),
    )?;
    let success_reads = board_success::SuccessRows {
        src: &src,
        role: role.clone(),
        rolled: rolled_successes,
        now,
    };
    let any_role = Filters {
        role: None,
        ..f.clone()
    };
    // MAU, known and anonymous users keep their KPI windows (docs/kpis.md);
    // features, roles and role × feature are period blocks.
    let (p30, p_features, p_roles, p90) = (
        people.rows(f, 30)?,
        people.rows_in(f, span(30))?,
        people.rows_in(&any_role, span(30))?,
        people.rows(f, 90)?,
    );
    // Rollup days are UTC days: a block grouped by the project's day reads
    // them only where the two agree (D-017, D-040).
    let utc_days = |days: i64| {
        board_people::utc_days(
            &f.tz,
            (now - Duration::seconds(span(days).start)).date_naive(),
            now.date_naive(),
        )
    };
    let w30 = clause(30)?;
    let w14 = clause(14)?;
    // Days are the reader's days (D-017).
    let day = f.day()?;
    let w7 = f.clause(7)?;

    let users_sql = format!(
        "SELECT count(DISTINCT CASE WHEN last_ts >= now() - INTERVAL '1 day' THEN distinct_id END) AS dau, \
         count(DISTINCT CASE WHEN last_ts >= now() - INTERVAL '7 days' THEN distinct_id END) AS wau, \
         count(DISTINCT distinct_id) AS mau FROM {p30} WHERE {USER}"
    );
    let known_sql = format!("SELECT count(DISTINCT distinct_id) AS n FROM {p90} WHERE {USER}");
    // Visitors who never logged in; the `$server` pseudo user is none
    // (#593 D).
    let anonymous_sql = format!(
        "SELECT count(DISTINCT distinct_id) AS n FROM {p30} WHERE NOT ({USER}) AND {NOT_SERVER}"
    );
    // Task completion (D-165) reads the features with a success event;
    // without them, the value is the share of sessions with a task.
    let completion = map
        .map(|(m, _)| {
            m.features
                .iter()
                .filter(|x| x.success.is_some())
                .map(|x| lit(&x.key))
                .collect::<Result<Vec<_>>>()
        })
        .transpose()?
        .filter(|keys| !keys.is_empty())
        .map(|keys| board_sessions::Completion {
            features: keys.join(", "),
            rolled: rolled_features.clone(),
        });
    let sessions = board_sessions::SessionRows {
        src: &src,
        role,
        task: &task,
        rolled: rolled_sessions,
        now,
        completion,
    };
    let sessions_sql = sessions.sessions_sql(f, span(7))?;
    // The last 7 days whatever the window, for the portfolio (#953,
    // D-149): only when the window is not those 7 days already (the
    // default window is, D-161).
    let week_sql = match &win {
        Some(w) if w.current != Span::days(7) => Some(sessions.sessions_sql(f, Span::days(7))?),
        _ => None,
    };
    let week = async {
        match &week_sql {
            Some(sql) => q.sql(project, sql).await.map(Some),
            None => Ok(None),
        }
    };
    // The insight cards read the same rows as the blocks, over their own
    // fixed windows (#452, D-059).
    let card_rows = insights::CardRows {
        people90: p90.clone(),
        people30: p30.clone(),
        roles30: people.rows(&any_role, 30)?,
        sessions90: sessions.rows(
            &Filters {
                release: None,
                ..f.clone()
            },
            Span::days(90),
        )?,
    };
    let dau_sql = if utc_days(14) {
        format!(
            "SELECT day AS date, count(DISTINCT distinct_id) AS n FROM {} WHERE {USER} GROUP BY 1 ORDER BY 1",
            people.rows_in(f, span(14))?
        )
    } else {
        format!(
            "SELECT {day} AS date, count(DISTINCT distinct_id) AS n FROM {src} WHERE {w14} AND {USER} GROUP BY 1 ORDER BY 1"
        )
    };
    let vitals_sql = vitals::p75_sql(&src, &w7);
    // People are users, as the active users they are a share of; uses and
    // success events count actions, on all traffic (#1165, D-192).
    let features_sql = if utc_days(30) {
        format!(
            "SELECT feature AS key, sum(events) AS uses, {USERS} AS users, \
             count(DISTINCT CASE WHEN {USER} THEN concat(distinct_id, '|', day) END) AS user_days \
             FROM {p_features} WHERE feature IS NOT NULL GROUP BY feature ORDER BY users DESC, uses DESC LIMIT 12"
        )
    } else {
        format!(
            "SELECT feature AS key, count(*) AS uses, {USERS} AS users, \
             count(DISTINCT CASE WHEN {USER} THEN concat(distinct_id, '|', {day}) END) AS user_days \
             FROM {src} WHERE {w30} AND feature IS NOT NULL GROUP BY feature ORDER BY users DESC, uses DESC LIMIT 12"
        )
    };
    // A role only visitors carry keeps its row, with no user: the filter
    // bar offers it.
    let roles_sql = format!(
        "SELECT role, {USERS} AS users FROM {p_roles} \
         GROUP BY role ORDER BY users DESC LIMIT 12"
    );
    let role_features_sql = format!(
        "SELECT role, feature, count(DISTINCT distinct_id) AS users FROM {p_roles} \
         WHERE role IS NOT NULL AND feature IS NOT NULL AND {USER} GROUP BY role, feature"
    );
    let releases_sql = sessions.releases_sql(f)?;
    // The lifecycle and the anonymous traffic of the window (#708, #709):
    // the same reads as the `lifecycle` command, so both agree.
    let life_reads = crate::lifecycle::Reads {
        src: &src,
        people: &people,
        success_list: &success_list,
        churn_days: map.map_or(14, |(m, _)| i64::from(m.churn_days())),
        plan_paid: map.and_then(|(m, _)| m.plan_paying_sql()),
    };
    let life = crate::lifecycle::compute(
        q,
        project,
        f,
        span(30),
        now,
        &life_reads,
        crate::lifecycle::By::None,
    );
    let anonymous_traffic = async {
        if anyone {
            crate::visitors::visitors(q, project, f, span(30), now, &src).await
        } else {
            Ok(None)
        }
    };
    // The environments and the stored row count do not depend on who did
    // what: they come from the segments, which are read once (#447), not
    // from a query.

    // Success events: 30 days (or the board's window) of the declared
    // events only: `success_day` for the closed days, the events for the
    // rest (#502, D-062).
    let success_sql = if successes.is_empty() {
        "SELECT CAST(NULL AS VARCHAR) AS event, 0 AS n, 0 AS users WHERE false".to_owned()
    } else {
        format!(
            "SELECT event, sum(events) AS n, {USERS} AS users FROM {} GROUP BY event",
            success_reads.rows_in(f, span(30), &success_list)?
        )
    };
    // The window's comparison (D-055, D-161): users of the window and of
    // the same length before it, and the sessions block before it.
    let compare = match &win {
        Some(w) if !reuse => {
            let users = |s: Span| -> Result<String> {
                Ok(format!(
                    "SELECT count(DISTINCT distinct_id) AS n FROM {} WHERE {USER}",
                    people.rows_in(f, s)?
                ))
            };
            Some((
                users(w.current)?,
                users(w.previous)?,
                sessions.sessions_sql(f, w.previous)?,
            ))
        }
        _ => None,
    };
    let compared = async {
        let Some((now_users, before_users, before_sessions)) = &compare else {
            return Ok::<_, EngineError>(None);
        };
        let (a, b, c) = futures::join!(
            q.sql(project, now_users),
            q.sql(project, before_users),
            q.sql(project, before_sessions),
        );
        Ok(Some((a?, b?, c?)))
    };
    // The daily curves (#1059): the window and as many days before it.
    let curve_plan =
        board_curves::Plan::of(win.as_ref().map(|w| (w.current, w.window.days)), &f.tz, now)?;
    let curve_reads = board_curves::Reads {
        src: &src,
        people: &people,
        sessions: &sessions,
        now,
    };
    let curves = board_curves::read(q, project, f, &curve_reads, curve_plan.as_ref(), reuse);
    // How people feel (#1118, D-178): the server line's spans, the window
    // and the one before (else the last 7 days and the 7 before).
    let mood = crate::mood_score::read(q, project, &src, f, server_spans, now);
    let (
        users,
        sessions,
        dau,
        vitals,
        features,
        roles,
        releases,
        stored,
        success,
        role_features,
        anonymous,
        known,
        compared,
        life,
        anonymous_traffic,
        week,
        curves,
        mood,
    ) = futures::join!(
        q.sql(project, &users_sql),
        board_kept::unless_kept(q, project, &sessions_sql, reuse),
        board_kept::unless_kept(q, project, &dau_sql, reuse),
        q.sql(project, &vitals_sql),
        board_kept::unless_kept(q, project, &features_sql, reuse),
        board_kept::unless_kept(q, project, &roles_sql, reuse),
        q.sql(project, &releases_sql),
        q.raw_summary(project),
        board_kept::unless_kept(q, project, &success_sql, reuse),
        board_kept::unless_kept(q, project, &role_features_sql, reuse),
        q.sql(project, &anonymous_sql),
        q.sql(project, &known_sql),
        compared,
        life,
        anonymous_traffic,
        week,
        curves,
        mood,
    );

    let mut b = Board {
        filters: Some(f.clone()),
        unavailable_days: unavailable,
        lifecycle: Some(life?).filter(|l| !l.is_empty()),
        visitors: anonymous_traffic?,
        mood: mood?,
        ..Board::default()
    };
    if let Some(r) = users?.rows.first() {
        b.users = Users {
            dau: int(r, "dau"),
            wau: int(r, "wau"),
            mau: int(r, "mau"),
            stickiness: if int(r, "mau") > 0 {
                int(r, "dau") as f64 / int(r, "mau") as f64
            } else {
                0.0
            },
            stickiness_range: Range::of(int(r, "dau"), int(r, "mau")),
            resurrected: 0,
            anonymous: anonymous?.rows.first().map_or(0, |r| int(r, "n")),
            known: known?.rows.first().map_or(0, |r| int(r, "n")),
        };
    }
    if let Some(r) = sessions?.rows.first() {
        b.sessions = sessions_of(r);
    }
    b.sessions_7d = week?.map(|w| w.rows.first().map(sessions_of).unwrap_or_default());
    let agent_span = span(30);
    if let Some(w) = win {
        let estimate = match &costed {
            Some((rolled, first)) => {
                let sizes = q.day_sizes(project, *first, now.date_naive()).await?;
                let mut e = crate::board_cost::cost(&w, f, rolled, &sizes, now);
                // It ran: confirmed, or under the threshold.
                e.confirm = false;
                Some(e)
            }
            None => None,
        };
        let mut window = w.window;
        window.estimate = estimate;
        if let Some((now_users, before_users, before_sessions)) = compared? {
            let n = |r: Option<&Map<String, Value>>| r.map_or(0, |r| int(r, "n"));
            window.current = Period {
                users: n(now_users.rows.first()),
                sessions: b.sessions.clone(),
            };
            window.previous = Period {
                users: n(before_users.rows.first()),
                sessions: before_sessions
                    .rows
                    .first()
                    .map(sessions_of)
                    .unwrap_or_default(),
            };
        }
        b.window = Some(window);
    }
    b.dau_series = dau?
        .rows
        .iter()
        .map(|r| (text(r, "date").unwrap_or_default(), int(r, "n")))
        .collect();
    b.curves = curves?;
    b.vitals = vitals?
        .rows
        .iter()
        .filter_map(|r| {
            let name = text(r, "name")?;
            let p75 = float(r, "p75");
            Some(Vital {
                rating: rating(&name, p75).into(),
                name,
                p75,
                samples: int(r, "samples"),
            })
        })
        .collect();
    b.features = features?
        .rows
        .iter()
        .map(|r| FeatureUse {
            key: text(r, "key").unwrap_or_default(),
            name: None,
            uses: int(r, "uses"),
            users: int(r, "users"),
            completed: 0,
            completed_users: 0,
            user_days: int(r, "user_days"),
            declared: false,
        })
        .collect();
    b.role_features = role_features?
        .rows
        .iter()
        .filter_map(|r| Some((text(r, "role")?, text(r, "feature")?, int(r, "users"))))
        .collect();
    let success_rows = success?.rows;
    if let Some((m, version)) = map {
        b.map_version = Some(version);
        b.quiet = crate::feature_signals::expected_quiet(m);
        for decl in &m.features {
            let of = |col: &str| {
                decl.success.as_deref().map_or(0, |ev| {
                    success_rows
                        .iter()
                        .filter(|r| text(r, "event").as_deref() == Some(ev))
                        .map(|r| int(r, col))
                        .sum()
                })
            };
            let (completed, completed_users) = (of("n"), of("users"));
            match b.features.iter_mut().find(|x| x.key == decl.key) {
                Some(x) => {
                    x.name = Some(decl.name.clone());
                    x.completed = completed;
                    x.completed_users = completed_users;
                    x.declared = true;
                }
                None => b.features.push(FeatureUse {
                    key: decl.key.clone(),
                    name: Some(decl.name.clone()),
                    uses: 0,
                    users: 0,
                    completed,
                    completed_users,
                    user_days: 0,
                    declared: true,
                }),
            }
        }
    }
    b.set_roles(&roles?.rows);
    if let Some(k) = kept {
        k.put_into(&mut b);
    }
    b.releases = releases?
        .rows
        .iter()
        .map(|r| ReleaseRow {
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
            value: value_of(r),
        })
        .collect();
    let stored = stored?;
    b.environments = stored.environments;
    let agents_seen = b
        .environments
        .iter()
        .any(|e| e == crate::agent_visitors::AGENT_ENVIRONMENT);
    let churn = map.map_or(14, |(m, _)| i64::from(m.churn_days()));
    let successes: Vec<(String, String)> = map
        .map(|(m, _)| {
            m.features
                .iter()
                .filter_map(|x| Some((x.key.clone(), x.success.clone()?)))
                .collect()
        })
        .unwrap_or_default();
    let funnel_defs: Vec<(String, Vec<String>)> = map
        .map(|(m, _)| {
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
    // The Retention tile's churn rate and median lifetime (#616): the
    // Churn page's users query, beside the other blocks, with the closed
    // days from `person_day` (#937).
    // The most used features' curves: the board's top of the list.
    let top_features: Vec<String> = b
        .features
        .iter()
        .filter(|x| x.users > 0)
        .take(board_curves::FEATURES)
        .map(|x| x.key.clone())
        .collect();
    let churn_reads = crate::churn::Reads {
        src: &src,
        anyone,
        role: &people.role,
        rolled: &people.rolled,
    };
    let (
        (mut cards, readiness, mut compared),
        journeys,
        cohorts,
        funnels,
        task_times,
        resurrected,
        retention,
        churn_line,
        server,
        coverage,
        (plan_moves, conversion, converted),
        audience,
        feature_curves,
        agent_visitors,
    ) = futures::try_join!(
        insights::compute(q, project, &card_rows, f, churn, &successes),
        insights::journeys(q, project, &success_reads, &journey_rows, f, &successes),
        insights::flag_cohorts(q, project, &src, map.map(|(m, _)| m), f),
        insights::funnels(q, project, &src, f, &funnel_defs),
        tasks::task_times(q, project, map.map(|(m, _)| m), f, &successes),
        tasks::resurrected(q, project, &p90, f, churn),
        tasks::retention(q, project, &p90, f),
        crate::churn::line(q, project, map.map(|(m, _)| m), f, &churn_reads),
        crate::board_backend::read(q, project, f, server_spans, map.map(|(m, _)| m), now),
        crate::capture_coverage::read(q, project, f, server_spans, now),
        // Plans (#712, #713, D-113): nothing without `plans:` in the map.
        crate::plans::read(q, project, f, map.map(|(m, _)| m), &card_rows.people90),
        crate::audience::read(q, project, now),
        board_curves::features(
            q,
            project,
            f,
            &curve_reads,
            curve_plan.as_ref().filter(|_| !reuse),
            &top_features,
        ),
        // The sessions by agents (#1094): their own environment, so the
        // blocks above never count them. No read when no stored event is
        // in it.
        async {
            if f.environment != openlens_event::DEFAULT_ENVIRONMENT || !agents_seen {
                return Ok::<_, EngineError>(None);
            }
            let m = map.map(|(m, _)| m);
            let v =
                crate::agent_visitors::sessions(q, project, &src, m, f, agent_span, now).await?;
            Ok((v.sessions > 0).then_some(v))
        },
    )?;
    if let Some(c) = b.curves.as_mut().filter(|_| !reuse) {
        c.features = feature_curves;
    }
    b.audience = audience;
    b.agent_visitors = agent_visitors;
    b.plans = plan_moves;
    if !conversion.is_empty() {
        cards.extend(conversion);
        cards.sort_by(|a, b| b.score.total_cmp(&a.score));
    }
    // Every comparison behind the cards, for `insights` (#1149).
    compared.extend(converted);
    compared.extend(insights::found::funnel_steps(&funnels));
    compared.extend(insights::found::flags(&cohorts));
    compared.extend(insights::found::vitals(&b.vitals));
    b.compared = crate::candidates::Compared::of(compared);
    b.server = Some(server);
    b.capture_coverage = Some(coverage);
    b.churn = Some(churn_line);
    b.retention_trend = tasks::retention_trend(&retention);
    b.retention = retention;
    b.task_times = task_times;
    b.users.resurrected = resurrected;
    cards.extend(insights::funnel_cards(&funnels));
    b.funnels = funnels;
    b.journeys = journeys;
    cards.extend(insights::flag_cards(&cohorts));
    b.flag_cohorts = cohorts;
    if b.vitals.iter().any(|v| {
        v.rating != "good" && vitals_guide(&v.name).is_some_and(|g| g.pages || g.name == "TTFB")
    }) {
        let (pages, attr) = futures::join!(
            vitals::pages(q, project, &src, f),
            vital_parts::attribution(q, project, &src, f)
        );
        b.vitals_why = vitals::explain(&b.vitals, &pages?, &attr?, true);
    } else {
        b.vitals_why = vitals::explain(&b.vitals, &[], &vital_parts::Attribution::default(), true);
    }
    if let Some(c) = insights::slow_pages(&b.vitals, &b.vitals_why) {
        cards.push(c);
        cards.sort_by(|a, b| b.score.total_cmp(&a.score));
    }
    cards.truncate(7);
    // The app outcomes behind each card (#1077, D-171).
    if let Some((m, _)) = map {
        crate::outcomes::tag(m, &mut cards);
    }
    b.insights = cards;
    b.readiness = readiness;
    b.total_events = i64::try_from(stored.rows).unwrap_or(i64::MAX);
    Ok(b)
}

impl Board {
    /// The roles and the role gaps from their rows (`role`, `users`):
    /// every named role, one without a user included; the row without a
    /// role only when it has users.
    fn set_roles(&mut self, rows: &[Map<String, Value>]) {
        for r in rows {
            let role = text(r, "role");
            let users = int(r, "users");
            match role.as_deref().and_then(|v| v.strip_prefix("unmatched:")) {
                Some(raw) => self.role_gaps.push((raw.to_owned(), users)),
                None if role.is_some() || users > 0 => self.roles.push(RoleUsers { role, users }),
                None => {}
            }
        }
    }
}

/// The sessions block from its row.
fn sessions_of(r: &Map<String, Value>) -> Sessions {
    let user_days = int(r, "user_days").max(1) as f64;
    Sessions {
        count: int(r, "sessions"),
        avg_secs: float(r, "avg_secs"),
        bounce_rate: float(r, "bounce_rate"),
        bounce_rate_range: Range::of_share(float(r, "bounce_rate"), int(r, "sessions")),
        error_rate: float(r, "error_rate"),
        error_rate_range: Range::of_share(float(r, "error_rate"), int(r, "sessions")),
        tasks_per_user_day: int(r, "tasks") as f64 / user_days,
        tasks_per_session: int(r, "tasks") as f64 / int(r, "sessions").max(1) as f64,
        value: value_of(r),
    }
}

/// The value number of a sessions or releases row (D-165): task
/// completion when the row carries it (`started`, `completed`), else the
/// share of its sessions that are over (`ended`, D-252) with a completed
/// task (`with_task`).
pub(crate) fn value_of(r: &Map<String, Value>) -> TaskValue {
    if r.contains_key("started") {
        TaskValue::new(int(r, "started"), int(r, "completed"), true)
    } else {
        TaskValue::new(int(r, "ended"), int(r, "with_task"), false)
    }
}
