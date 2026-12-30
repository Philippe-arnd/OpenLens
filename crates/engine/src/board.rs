//! The board (#452): the numbers of every block, and the filter bar's
//! options. No block reads a projection held in memory (#502, D-051): the
//! people and sessions blocks combine the daily rollups of closed days with
//! the events of the other days (D-040, D-047); success events and Web
//! Vitals are event-filtered scans of 30 and 7 days. Flag cohorts read their
//! own window of days from the files.
//!
//! What no block of the home page shows (comparisons, retention, releases
//! table, journeys, funnels, task times) is computed on demand
//! ([`board_detail()`], #1198).
//!
//! The period blocks (sessions, tasks, errors, the daily active series,
//! features, roles and success events) read 7, 14 or 30 days, or, on the
//! board pages, the last 28 days and the 28 before (D-373, [`board_window`]),
//! or a date range or past release (#513, D-060).

use super::*;
use crate::board_blocks::{Block, Blocks, only};
use crate::board_filters::{newest_releases, roles_sql};
use crate::board_rows::{Month, sessions_of};
use crate::board_unread::Unread;
use crate::population::{FOLLOWED, people_days, user_days, users_of_a_day, users_over};
use crate::unavailable::Table;

/// Features read at most: every one a map can declare, and as many others.
/// A guard on memory, not what a page shows: each reader cuts the list to
/// its own length.
const FEATURES: usize = 2 * openlens_featuremap::MAX_FEATURES;

/// Compute the whole board for a project, with its feature map when it has
/// one: what the home page shows ([`board_reusing`]) and the parts on
/// demand ([`board_detail()`]). Queries run concurrently. A block that
/// cannot be read fails it ([`Board::all_read`]).
pub async fn board(
    q: &QueryEngine,
    project: &str,
    f: &Filters,
    map: Option<(&FeatureMap, i64)>,
) -> Result<FullBoard> {
    let long = Long::of(q, project, f, map.map(|(_, v)| v)).await;
    let home = Box::pin(board_reusing(q, project, f, map, None, &long)).await?;
    home.all_read()?;
    let detail = Box::pin(board_detail(q, project, f, map, &home)).await?;
    Ok(FullBoard::of(home, detail))
}

/// What the home page of the board shows, with the period blocks `kept`
/// from an earlier board of the same filters and map over the same closed
/// days (#516, D-064): they are not read again. The numbers read through
/// `long` may be kept ones too (D-266); every other block is read now. One
/// of [`BoardBlock`] that fails is left out and named in
/// [`Board::unread`] (D-269).
pub async fn board_reusing(
    q: &QueryEngine,
    project: &str,
    f: &Filters,
    map: Option<(&FeatureMap, i64)>,
    kept: Option<&board_kept::PeriodBlocks>,
    long: &Long<'_>,
) -> Result<Board> {
    board_of(q, project, f, map, kept, long, Blocks::Every).await
}

/// [`board_reusing`] with some of its `blocks` only: the others are left as
/// on a board without data, so the caller must know which ones it asked for.
pub(crate) async fn board_of(
    q: &QueryEngine,
    project: &str,
    f: &Filters,
    map: Option<(&FeatureMap, i64)>,
    kept: Option<&board_kept::PeriodBlocks>,
    long: &Long<'_>,
    blocks: Blocks<'_>,
) -> Result<Board> {
    let q = &q.with_params(&f.params()?);
    // With anonymous users, a number of people over several days is the
    // average of its days, which are those of UTC (D-322).
    let daily = q.daily(project).await?;
    let f = &f.on_days_of(daily);
    let reuse = kept.is_some();
    let every = blocks.every();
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
    // The sessions block does the same with `session_day` (#498, D-047).
    let now = period::clock();
    // The board pages read their period blocks over the last 28 whole days
    // (D-373), or a date range or past release they ask for (D-060); every
    // other caller keeps the fixed windows.
    let states = long.releases(&f.environment, &f.tz);
    let win = board_window::resolve_with((q, project), states, f, now).await?;
    // The comparison reaches twice the window back (more for a range in
    // the past).
    let back = win
        .as_ref()
        .map_or(90, |w| w.previous.start / 86_400 + 2)
        .max(90);
    let version = map.map(|(_, v)| v);
    // Task completion reads `session_feature_day` the same way (D-165), and
    // success events `success_day` (D-062).
    let (rolled_people, rolled_sessions, rolled_features, rolled_successes) = futures::try_join!(
        board_people::rolled_days_back(q, project, "person_day", version, now, back),
        board_people::rolled_days_back(q, project, "session_day", version, now, back),
        board_people::rolled_days_back(q, project, "session_feature_day", version, now, back),
        board_people::rolled_days_back(q, project, "success_day", version, now, back),
    )?;
    // Completed tasks are success events when the map declares them;
    // without a map, every feature use counts.
    let tasks = board_sessions::success_features(map.map(|(m, _)| m), None)?;
    // A day with neither its events nor rollups made with the map in
    // force counts nobody: the board names it (#489, D-070).
    let mut tables = vec![Table::sessions(&rolled_sessions)];
    if tasks.is_some() {
        tables.push(Table::session_features(&rolled_features));
        tables.push(Table::successes(&rolled_successes));
    }
    let first_day = (now - Duration::days(back - 1)).date_naive();
    let unavailable = crate::unavailable::days(q, project, first_day, &rolled_people, &tables, now);
    let unavailable = only(every, unavailable).await?;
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
    let role = map.map_or_else(|| "role".to_owned(), |(m, _)| lookups(m).0);
    let task = board_sessions::task_of(tasks.as_ref());
    let people = board_people::People {
        src: &src,
        role: role.clone(),
        task,
        rolled: rolled_people,
        now,
    };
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
    // features and roles are period blocks.
    let (p7, p30, p_features, p_roles, p90) = (
        people.rows(f, 7)?,
        people.rows(f, 30)?,
        people.days_in(f, span(30), true)?,
        people.rows_in(&any_role, span(30))?,
        people.rows(f, 90)?,
    );
    let w7 = f.clause(7)?;

    let users_sql = if daily.on() {
        format!(
            "SELECT {} AS dau, {} AS followed, {} AS wau FROM {p7}",
            users_of_a_day(USER, now),
            users_of_a_day(FOLLOWED, now),
            users_over("day", Span::days(7)),
        )
    } else {
        format!(
            "SELECT count(DISTINCT CASE WHEN last_ts >= now() - INTERVAL '1 day' THEN distinct_id END) AS dau, \
             count(DISTINCT distinct_id) AS wau FROM {p7} WHERE {USER}"
        )
    };
    // Visitors who never logged in; the `$server` pseudo user is none
    // (#593 D).
    let month_sql = if daily.on() {
        // Somebody who came as a visitor and signed in the same day is a
        // user, not a visitor as well.
        vec![
            format!("SELECT count(DISTINCT distinct_id) AS n FROM {p30} WHERE {FOLLOWED}"),
            format!("SELECT count(DISTINCT distinct_id) AS n FROM {p90} WHERE {FOLLOWED}"),
            format!(
                "SELECT {} AS users, {} AS n FROM {p30} WHERE {NOT_SERVER}",
                user_days("day", ""),
                people_days("day"),
            ),
        ]
    } else {
        // One read of the 90 days: whoever came in the last 30 has their
        // last event there. Older visitors are in no number, and without
        // cookies each day has its own: they are left out before the grouping.
        let recent = format!("last_ts >= {}", before(now, Span::days(30).start));
        vec![format!(
            "SELECT sum(CASE WHEN {USER} THEN 1 ELSE 0 END) AS known, \
             sum(CASE WHEN {USER} AND {recent} THEN 1 ELSE 0 END) AS mau, \
             sum(CASE WHEN NOT ({USER}) AND {NOT_SERVER} AND {recent} THEN 1 ELSE 0 END) AS anonymous \
             FROM (SELECT distinct_id, max(last_ts) AS last_ts FROM {p90} \
             WHERE {USER} OR ({NOT_SERVER} AND {recent}) GROUP BY distinct_id) AS p"
        )]
    };
    let counted = async {
        let reads = month_sql.iter().map(|sql| q.sql(project, sql));
        let read = futures::future::try_join_all(reads).await?;
        let n = |i: usize, col| {
            let row = read.get(i).and_then(|r| r.rows.first());
            row.map_or(0, |r| int(r, col))
        };
        Ok::<_, EngineError>(if daily.on() {
            (n(0, "n"), n(1, "n"), n(2, "n"), n(2, "users"))
        } else {
            (n(0, "mau"), n(0, "known"), n(0, "anonymous"), 0)
        })
    };
    let month = async {
        Ok::<_, EngineError>(if daily.on() {
            let (followed, known, everyone, users) =
                long.read("users of the days", counted).await?;
            let month = Span::days(30);
            let mau = month.mean(daily, users);
            Month {
                mau,
                known,
                // The rest of everybody who came on an average day, rounded
                // once; not nobody when a visitor came.
                anonymous: population::whole(
                    month.average(daily.of_all(), everyone) - month.average(daily, users),
                )
                .max(i64::from(everyone > users)),
                everyone: Some(month.mean(daily.of_all(), everyone)),
                followed,
                days: users,
            }
        } else {
            let once = async {
                let (mau, known, anonymous, _) = counted.await?;
                Ok::<_, EngineError>((mau, known, anonymous))
            };
            let (mau, known, anonymous) = long.read("users", once).await?;
            Month {
                mau,
                known,
                anonymous,
                everyone: None,
                followed: mau,
                days: mau,
            }
        })
    };
    let sessions = board_sessions::SessionRows::of(
        &src,
        role,
        tasks.as_ref(),
        (rolled_sessions, rolled_features),
        now,
    );
    let sessions_sql = sessions.sessions_sql(f, span(7))?;
    // The last 7 days whatever the window, for the portfolio (#953,
    // D-149): only when the window is not those 7 days already.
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
    // Days are the reader's days (D-137), here and in the features block.
    let dau_sql = format!(
        "SELECT day AS date, count(DISTINCT distinct_id) AS n FROM {} WHERE {USER} GROUP BY 1 ORDER BY 1",
        people.days_in(f, span(14), false)?
    );
    let vitals_sql = vitals::p75_sql(&src, &w7);
    // People are users, as the active users they are a share of; uses and
    // success events count actions, on all traffic (#1165, D-192). Each
    // person is put on one row per feature, then counted: the people and the
    // days that two `count(DISTINCT …)` hold for a feature have to fit in
    // memory, and those of a large app did not (D-267). The declared ones
    // come first, so no number of others pushes one out: without its row, a
    // feature in use would be said to be unused.
    let declared = keylist::among(
        "feature",
        map.iter()
            .flat_map(|(m, _)| m.features.iter().map(|x| x.key.as_str())),
    )?;
    let feature_users = if daily.on() { "days" } else { "1" };
    let features_sql = format!(
        "SELECT feature AS key, sum(uses) AS uses, \
         {users} AS users, \
         sum(CASE WHEN {USER} THEN days ELSE 0 END) AS user_days, \
         CASE WHEN {declared} THEN 1 ELSE 0 END AS declared FROM \
         (SELECT feature, distinct_id, sum(uses) AS uses, count(*) AS days FROM \
          (SELECT feature, distinct_id, day, sum(events) AS uses FROM {p_features} \
           WHERE feature IS NOT NULL GROUP BY feature, distinct_id, day) AS d \
          GROUP BY feature, distinct_id) AS p \
         GROUP BY feature ORDER BY declared DESC, users DESC, uses DESC LIMIT {FEATURES}",
        users = population::per_day(
            &format!("sum(CASE WHEN {USER} THEN {feature_users} ELSE 0 END)"),
            span(30)
        ),
    );
    // A role only visitors carry keeps its row, with no user: the filter
    // bar offers it.
    let roles_sql = roles_sql(&p_roles, span(30));
    // The latest releases, by name: the ones the window read, else a read of
    // their own.
    let newest = async {
        match &win {
            Some(w) => Ok(w.newest.clone()),
            None => {
                let rolled = crate::releases::rolled_days(q, project, now).await?;
                newest_releases(
                    q,
                    project,
                    f,
                    &src,
                    &people.role,
                    &rolled,
                    board_window::NEWEST,
                )
                .await
            }
        }
    };
    // The lifecycle and the anonymous traffic of the window (#708, #709):
    // the same reads as the `lifecycle` command, so both agree.
    let life_reads = crate::lifecycle::Reads {
        src: &src,
        people: &people,
        success_list: tasks.as_ref().map_or("", |(_, event)| event.as_str()),
        churn_days: map.map_or(14, |(m, _)| i64::from(m.churn_days())),
        plan_paid: map.and_then(|(m, _)| m.plan_paying_sql()),
    };
    let life = async {
        let by = crate::lifecycle::By::None;
        let read = crate::lifecycle::compute(q, project, f, span(30), now, &life_reads, by);
        read.await.map(Some)
    };
    let anonymous_traffic = async {
        if anyone {
            let read = crate::visitors::visitors(q, project, f, span(30), now, &src);
            long.read_window("visitors", read).await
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
    let success_sql = match &tasks {
        None => "SELECT CAST(NULL AS VARCHAR) AS event, 0 AS n, 0 AS users WHERE false".to_owned(),
        Some((_, event)) => format!(
            "SELECT event, sum(events) AS n, {} AS users FROM {} GROUP BY event",
            user_days("first_ts", ""),
            success_reads.rows_in(f, span(30), event)?
        ),
    };
    // The window's comparison (D-055, D-161): users of the window and of
    // the same length before it, and the sessions block before it. The
    // headline numbers already count the users of the last 7 days.
    let of_the_week = |w: &board_window::Resolved| {
        !daily.on() && blocks.has(Block::Users) && w.current == Span::days(7)
    };
    let compare = match &win {
        Some(w) if !reuse => {
            let users = |s: Span| -> Result<String> {
                Ok(format!(
                    "SELECT {} AS n FROM {} WHERE {USER}",
                    people_days("day"),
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
    // The features in the period before (#1312).
    let before_sql = match &win {
        Some(w) if every && !reuse => {
            let wanted = tasks.as_ref().map(|(_, event)| event.as_str());
            board_features::sql(f, &people, (&success_reads, wanted), w, daily)?
        }
        _ => None,
    };
    let features_before = async {
        match &before_sql {
            Some(sql) => q.sql(project, sql).await.map(Some),
            None => Ok(None),
        }
    };
    let compared = async {
        let Some((now_users, before_users, before_sessions)) = &compare else {
            return Ok::<_, EngineError>(None);
        };
        let alone = win.as_ref().is_some_and(|w| !w.compared());
        let (a, b, c) = futures::join!(
            board_kept::unless_kept(q, project, now_users, win.as_ref().is_some_and(of_the_week)),
            board_kept::unless_kept(q, project, before_users, alone),
            board_kept::unless_kept(q, project, before_sessions, alone),
        );
        Ok(Some((a?, b?, c?)))
    };
    // The daily curves (#1059): the window and as many days before it, if
    // the data go back that far.
    let curve_plan =
        board_curves::Plan::of(win.as_ref().map(|w| (w.current, w.window.days)), &f.tz, now)?;
    let curve_plan = match &win {
        Some(w) if !w.compared() => curve_plan.map(board_curves::Plan::alone),
        _ => curve_plan,
    };
    let curve_reads = board_curves::Reads {
        src: &src,
        people: &people,
        sessions: &sessions,
        now,
    };
    let curves = board_curves::read(q, project, f, &curve_reads, curve_plan.as_ref(), reuse);
    // How people feel (#1118, D-178): the server line's spans, the window
    // and the one before (else the last 7 days and the 7 before), and the
    // last 7 days for the portfolio, as the sessions above.
    let mood = async {
        let read = |spans| crate::mood_score::read(q, project, &src, f, spans, now);
        let week = async {
            match &week_sql {
                Some(_) => read(crate::board_backend::spans(None)).await,
                None => Ok(None),
            }
        };
        futures::try_join!(read(server_spans), week)
    };
    let today = period::today(q, project, f, &people);
    let movement = async {
        match &win {
            Some(w) if !reuse => {
                board_movement::read(q, project, f, &people, w, (anyone, daily)).await
            }
            _ => Ok(None),
        }
    };
    // The most frequent errors (#1313): the text of an error is in no daily
    // table, so they are kept as the long numbers are.
    let top_errors = async {
        match &win {
            Some(w) => {
                let read = board_errors::read(q, project, f, &src, w, now);
                long.read_window("top errors", read).await.map(Some)
            }
            None => Ok(None),
        }
    };
    // Performance (D-374): the same spans, and the days of the curves.
    let visits = performance::Reads {
        src: &src,
        role: &people.role,
        back,
        now,
    };
    let performance = performance::read(q, project, f, &visits, server_spans, curve_plan.as_ref());
    // A period block that is kept, or that nobody asked for.
    let skip = |block| reuse || !blocks.has(block);
    let (
        users,
        sessions,
        dau,
        vitals,
        features,
        roles,
        newest,
        stored,
        success,
        month,
        compared,
        life,
        anonymous_traffic,
        week,
        curves,
        mood,
        today,
        movement,
        features_before,
        top_errors,
        performance,
    ) = futures::join!(
        board_kept::unless_kept(q, project, &users_sql, !blocks.has(Block::Users)),
        board_kept::unless_kept(q, project, &sessions_sql, skip(Block::Sessions)),
        board_kept::unless_kept(q, project, &dau_sql, reuse || !every),
        board_kept::unless_kept(q, project, &vitals_sql, !blocks.has(Block::Vitals)),
        board_kept::unless_kept(q, project, &features_sql, skip(Block::Features)),
        board_kept::unless_kept(q, project, &roles_sql, reuse || !every),
        only(every, newest),
        only(every, q.raw_summary(project)),
        board_kept::unless_kept(q, project, &success_sql, skip(Block::Features)),
        only(blocks.has(Block::Users), month),
        compared,
        only(blocks.has(Block::Lifecycle), life),
        only(every, anonymous_traffic),
        week,
        only(every, curves),
        only(every, mood),
        only(every, today),
        only(every, movement),
        features_before,
        only(every, top_errors),
        only(every && !reuse, Box::pin(performance)),
    );

    let mut unread = Unread::default();
    let mut b = Board {
        filters: Some(f.clone()),
        unavailable_days: unavailable,
        lifecycle: unread
            .take(BoardBlock::Lifecycle, life)?
            .flatten()
            .filter(|l| !l.is_empty()),
        visitors: unread
            .take(BoardBlock::Visitors, anonymous_traffic)?
            .flatten(),
        today: today?,
        newest_releases: newest?,
        read: Some(ReadAt {
            now,
            window: win.as_ref().map(|w| w.current),
        }),
        ..Board::default()
    };
    (b.mood, b.mood_7d) = unread.take(BoardBlock::Mood, mood)?.unwrap_or_default();
    let month = month?;
    if every {
        b.population = population::of(q, project, &f.environment).await;
    }
    if let Some(r) = users?.rows.first() {
        b.users = month.users(int(r, "dau"), int(r, "wau"), int(r, "followed"), daily);
    }
    if let Some(r) = sessions?.rows.first() {
        b.sessions = sessions_of(r);
    }
    b.sessions_7d = week?.map(|w| w.rows.first().map(sessions_of).unwrap_or_default());
    let agent_span = span(30);
    // Whom the use of the features is a share of, before the average.
    let mut active_days = month.days;
    let features_read = unread.take(BoardBlock::FeatureMoves, features_before)?;
    let mut features_before = features_read.flatten().zip(win.as_ref()).map(|(r, w)| {
        // Its active people are read with the window's comparison, below.
        board_features::Before::of(&r.rows, w, daily)
    });
    if let Some(w) = win {
        let (in_headline, compares) = (of_the_week(&w), w.compared());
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
            active_days = if in_headline {
                b.users.wau
            } else {
                n(now_users.rows.first())
            };
            let before_days = n(before_users.rows.first());
            if let Some(b) = &mut features_before {
                b.active = before_days;
            }
            let (now, before) = ((w.current, active_days), (w.previous, before_days));
            window.users_change = population::change(daily, now, before);
            window.current = Period {
                users: w.current.mean(daily, active_days),
                sessions: b.sessions.clone(),
            };
            window.previous = compares.then(|| Period {
                users: w.previous.mean(daily, before_days),
                sessions: before_sessions
                    .rows
                    .first()
                    .map(sessions_of)
                    .unwrap_or_default(),
            });
        }
        b.window = Some(window);
    }
    b.dau_series = dau?
        .rows
        .iter()
        .map(|r| (text(r, "date").unwrap_or_default(), int(r, "n")))
        .collect();
    b.curves = unread.take(BoardBlock::Curves, curves)?.flatten();
    b.movement = unread.take(BoardBlock::Movement, movement)?.flatten();
    b.performance = unread.take(BoardBlock::Performance, performance)?.flatten();
    b.vitals = unread
        .take(BoardBlock::Vitals, vitals)?
        .map(|r| r.rows)
        .unwrap_or_default()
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
    // The shares are made before the averages of anonymous users.
    let part = |n: i64, of: i64| (of > 0).then(|| (n as f64 / of as f64).min(1.0));
    let counted = |users: i64, user_days: i64| if daily.on() { user_days } else { users };
    b.features = features?
        .rows
        .iter()
        .map(|r| {
            let (users, user_days) = (int(r, "users"), int(r, "user_days"));
            FeatureUse {
                key: text(r, "key").unwrap_or_default(),
                name: None,
                uses: int(r, "uses"),
                users,
                completed: 0,
                completed_users: 0,
                user_days,
                share: part(counted(users, user_days), active_days),
                success_rate: None,
                success_of: counted(users, user_days),
                declared: false,
                before: None,
                no_before: None,
            }
        })
        .collect();
    // The most used first, declared or not.
    b.features.sort_by(|x, y| {
        (y.users, y.uses)
            .cmp(&(x.users, x.uses))
            .then_with(|| x.key.cmp(&y.key))
    });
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
            let (completed, reached) = (of("n"), of("users"));
            let completed_users = agent_span.mean(daily, reached);
            match b.features.iter_mut().find(|x| x.key == decl.key) {
                Some(x) => {
                    x.name = Some(decl.name.clone());
                    x.completed = completed;
                    x.completed_users = completed_users.min(x.users);
                    x.success_rate = decl
                        .success
                        .as_ref()
                        .and_then(|_| part(reached, counted(x.users, x.user_days)));
                    x.declared = true;
                }
                None => b.features.push(FeatureUse {
                    key: decl.key.clone(),
                    name: Some(decl.name.clone()),
                    uses: 0,
                    users: 0,
                    completed,
                    // Never more than its users.
                    completed_users: 0,
                    user_days: 0,
                    share: part(0, active_days),
                    success_rate: None,
                    success_of: 0,
                    declared: true,
                    before: None,
                    no_before: None,
                }),
            }
        }
    }
    if let Some(before) = &features_before {
        let success = |key: &str| {
            let of_key = |(m, _): &(&FeatureMap, i64)| {
                m.features.iter().find(|x| x.key == key)?.success.clone()
            };
            map.as_ref().and_then(of_key)
        };
        for x in &mut b.features {
            let event = success(&x.key);
            let done = success_rows
                .iter()
                .filter(|r| event.is_some() && text(r, "event") == event)
                .map(|r| int(r, "users"))
                .sum();
            let now = (x.success_of, done, active_days);
            x.before = Some(before.feature(&x.key, event.as_deref(), now));
        }
    }
    // Plans (#712, #713, D-113): nothing without `plans:` in the map.
    let plan_moves = only(
        blocks.has(Block::Plans),
        crate::plans::read(q, project, f, map.map(|(m, _)| m), &p90),
    );
    let churn_reads = crate::churn::Reads {
        src: &src,
        anyone,
        role: &people.role,
        rolled: &people.rolled,
    };
    if !every {
        if blocks.has(Block::Churn) {
            let line = crate::churn::line(q, project, map.map(|(m, _)| m), f, &churn_reads);
            b.churn = unread.take(BoardBlock::Churn, line.await)?;
        }
        // No KPI is read from what follows.
        b.plans = unread.take(BoardBlock::Plans, plan_moves.await)?.flatten();
        b.unread = unread.blocks();
        return Ok(b);
    }
    b.set_roles(&roles?.rows);
    if let Some(k) = kept {
        k.put_into(&mut b);
    }
    b.name_moves();
    b.top_errors = unread
        .take(BoardBlock::TopErrors, top_errors)?
        .flatten()
        .map(|groups| TopErrors::of(groups, &b.sessions));
    let stored = stored?;
    b.environments = stored.environments;
    let agents_seen = b
        .environments
        .iter()
        .any(|e| e == crate::agent_visitors::AGENT_ENVIRONMENT);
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
    let (
        cohorts,
        churn_line,
        server,
        coverage,
        plan_moves,
        audience,
        feature_curves,
        agent_visitors,
    ) = futures::join!(
        insights::flag_cohorts(q, project, &src, map.map(|(m, _)| m), f),
        crate::churn::with_days(q, project, map.map(|(m, _)| m), f, &churn_reads),
        crate::board_backend::read(q, project, f, server_spans, map.map(|(m, _)| m), now),
        crate::capture_coverage::read(q, project, f, server_spans, now),
        plan_moves,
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
    );
    match unread.take(BoardBlock::Curves, feature_curves)? {
        Some(of_features) => {
            if let Some(c) = b.curves.as_mut().filter(|_| !reuse) {
                c.features = of_features;
            }
        }
        // One block: curves for some of the numbers only would leave the
        // reader to guess which are missing.
        None => b.curves = None,
    }
    b.audience = audience?;
    b.agent_visitors = unread
        .take(BoardBlock::AgentVisitors, agent_visitors)?
        .flatten();
    b.plans = unread.take(BoardBlock::Plans, plan_moves)?.flatten();
    b.server = unread.take(BoardBlock::Server, server)?;
    b.capture_coverage = unread.take(BoardBlock::CaptureCoverage, coverage)?;
    b.churn = unread.take(BoardBlock::Churn, churn_line)?;
    b.flag_cohorts = unread
        .take(BoardBlock::FlagCohorts, cohorts)?
        .unwrap_or_default();
    b.unread = unread.blocks();
    b.total_events = i64::try_from(stored.rows).unwrap_or(i64::MAX);
    Ok(b)
}
