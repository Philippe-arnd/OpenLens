//! One feature over a period, day by day, with the same number of days
//! before (#1362): its users, their share of the active users, how many
//! finish, the sessions with an error on it, and the visits that did well on
//! its pages. Each with its value, the value before, its 95% range and how
//! it stands against the owner's goal (D-376).
//!
//! - **Whole days** of the reader's zone, or of UTC when some users are
//!   measured anonymously (D-322). Both periods have as many days.
//! - **Users, share and finished** are the board's ([`crate::FeatureUse`]):
//!   the closed days come from `person_day` and `success_day`, the others
//!   from the events. Who succeeded twice in one UTC day counts on the
//!   first of its local days, the only time the daily table keeps.
//! - **Sessions with an error** are those of a feature's health (D-169): on
//!   its pages, or naming it. No daily table says which feature an error is
//!   on, so the `$error` events are read, in one scan of the two periods.
//!   This is a page of its own, not a block of the home page.
//! - **Performance** is that of Home (D-374), on the pages of the feature
//!   only. The daily tables keep a visit's worst values whatever the page,
//!   so the `$vital` events are read, in one scan too.
//! - Nothing is judged: a value is set against the goal of the project, and
//!   its range says whether it is too close to call.

use chrono::{DateTime, Duration, NaiveDate, Utc};
use openlens_featuremap::{Feature, FeatureMap};
use openlens_query::QueryEngine;
use serde::Serialize;
use serde_json::{Map, Value};

use crate::board_people::{self, People};
use crate::board_success::SuccessRows;
use crate::goals::{self, Goal, Spread, Standing};
use crate::maphealth::ROUTE_SQL;
use crate::performance::{MEASURED, good_sql};
use crate::ranges::{self, Range};
use crate::{EngineError, Filters, Result, Span, USER, Window, int, lit, lookups, source, text};

/// The period when none is asked for, in days: four weeks hold each day of
/// the week as often as the four before.
pub const DAYS: i64 = 28;
/// The longest period, in days: as many are read before it.
pub const MAX_DAYS: i64 = 90;

/// The goal a measure is set against.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct Against {
    /// The goal's id; none for a target of the feature map.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub goal: Option<String>,
    /// The target.
    pub target: f64,
    /// Higher is better.
    pub higher_is_better: bool,
    /// The goal's last day (`YYYY-MM-DD`); none for a target of the map.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub deadline: Option<String>,
}

/// One measure over the period and the days before it.
#[derive(Debug, Clone, Default, PartialEq, Serialize)]
pub struct Measure {
    /// Over the period; none for a share of nothing.
    pub value: Option<f64>,
    /// Over as many days before.
    pub before: Option<f64>,
    /// What a share is out of (with anonymous users, each person counts
    /// once a day); none for a count.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub of: Option<i64>,
    /// The same, before.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub of_before: Option<i64>,
    /// The 95% range of `value`; none for a count.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub range: Option<Range>,
    /// The 95% range of `value` minus `before`; none for a count.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub change: Option<Range>,
    /// The goal on it, when there is one.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub against: Option<Against>,
    /// How `value` stands against that goal.
    pub standing: Standing,
    /// One value per day of the period.
    pub daily: Vec<Option<f64>>,
    /// One value per day before it.
    pub daily_before: Vec<Option<f64>>,
}

/// A part of the answer that could not be read.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum Part {
    /// `users` and `share`, and `finished`, a share of these users.
    Users,
    /// `finished`.
    Finished,
    /// `error_sessions`.
    ErrorSessions,
    /// `performance`.
    Performance,
    /// The goals of the project: no measure is set against one.
    Goals,
}

/// One feature over a period, day by day.
#[derive(Debug, Clone, Default, PartialEq, Serialize)]
pub struct Trend {
    /// The feature's key.
    pub key: String,
    /// Its name.
    pub name: String,
    /// The environment read.
    pub environment: String,
    /// The days of the period (`YYYY-MM-DD`), oldest first.
    pub days: Vec<String>,
    /// As many days before them.
    pub days_before: Vec<String>,
    /// How many people used it: over the period, each once, or the average
    /// per day with anonymous users.
    pub users: Option<Measure>,
    /// The share of the active users who used it.
    pub share: Option<Measure>,
    /// The share of its users who reached its success event; none without
    /// one in the map.
    pub finished: Option<Measure>,
    /// The share of its sessions with an error on it.
    pub error_sessions: Option<Measure>,
    /// The share of the visits measured on its pages that did well there, by
    /// the rule of Home (D-374); no value without such a visit.
    pub performance: Option<Measure>,
    /// The parts that could not be read now, for the measures absent.
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub unread: Vec<Part>,
}

/// The two periods, as days and as the spans the queries read.
struct Periods {
    /// The days before, then those of the period.
    days: Vec<NaiveDate>,
    /// The first day of the period.
    from: NaiveDate,
    current: Span,
    previous: Span,
    both: Span,
    now: DateTime<Utc>,
}

impl Periods {
    /// From the day `from` to the day `to` in the zone `tz`, and as many
    /// days before.
    fn of(tz: &str, from: NaiveDate, to: NaiveDate, now: DateTime<Utc>) -> Result<Self> {
        // The rules of any date range: not in the future, within what is
        // kept.
        let current = crate::board_range::range(tz, from, to, now)?.current;
        let n = (to - from).num_days() + 1;
        if n > MAX_DAYS {
            return Err(EngineError::InvalidFilter(
                "the period is longer than 90 days",
            ));
        }
        let first = from
            .checked_sub_signed(Duration::days(n))
            .ok_or(EngineError::InvalidFilter("a day is out of range"))?;
        let start = crate::board_range::start_of(crate::board_range::zone(tz)?, first);
        let start = crate::board_window::whole_seconds_up(now - start);
        Ok(Self {
            days: first.iter_days().take_while(|d| *d <= to).collect(),
            from,
            current,
            previous: Span {
                start,
                end: current.start,
            },
            both: Span {
                start,
                end: current.end,
            },
            now,
        })
    }

    /// The closed days of `table` rolled up with the map `version`.
    async fn rolled(
        &self,
        q: &QueryEngine,
        project: &str,
        table: &'static str,
        version: i64,
    ) -> Result<Vec<NaiveDate>> {
        let back = self.both.start / 86_400 + 2;
        board_people::rolled_days_back(q, project, table, Some(version), self.now, back).await
    }

    /// `per_day` of each day's row of `rows` (by its `date`), the days
    /// before first.
    fn each<T>(
        &self,
        rows: &[Map<String, Value>],
        per_day: impl Fn(Option<&Map<String, Value>>) -> T,
    ) -> (Vec<T>, Vec<T>) {
        let by_day: std::collections::HashMap<String, &Map<String, Value>> = rows
            .iter()
            .filter_map(|r| Some((text(r, "date")?, r)))
            .collect();
        let of = |d: &NaiveDate| per_day(by_day.get(&d.format("%Y-%m-%d").to_string()).copied());
        let (before, now): (Vec<&NaiveDate>, Vec<&NaiveDate>) =
            self.days.iter().partition(|d| **d < self.from);
        (
            before.into_iter().map(&of).collect(),
            now.into_iter().map(&of).collect(),
        )
    }
}

/// `k` things out of `n`.
type Counted = (i64, i64);

/// The share of a pair; none of nothing.
fn part((k, n): Counted) -> Option<f64> {
    (n > 0).then(|| k.clamp(0, n) as f64 / n as f64)
}

/// The pairs of a share: over the period, before it, and per day of each.
#[derive(Debug, Clone, Default)]
struct Pairs {
    now: Counted,
    before: Counted,
    daily: Vec<Counted>,
    daily_before: Vec<Counted>,
}

impl Pairs {
    /// The measure these pairs make, against the goal `against`.
    fn measure(&self, against: Option<Against>) -> Measure {
        let value = part(self.now);
        let range = Range::of(self.now.0, self.now.1);
        let standing = against.as_ref().map_or(Standing::None, |a| {
            let spread = range.map_or(Spread::Unknown, Spread::Range);
            goals::standing(value, spread, a.target, a.higher_is_better)
        });
        Measure {
            value,
            before: part(self.before),
            of: Some(self.now.1),
            of_before: Some(self.before.1),
            range,
            change: ranges::change(self.before, self.now),
            against,
            standing,
            daily: self.daily.iter().copied().map(part).collect(),
            daily_before: self.daily_before.iter().copied().map(part).collect(),
        }
    }
}

/// The goal of the project on the measure `kpi` of `feature`, under its key
/// or a former one.
fn goal_on(goals: &[Goal], kpi: &str, feature: &Feature, today: NaiveDate) -> Option<Against> {
    std::iter::once(&feature.key)
        .chain(&feature.renamed_from)
        .find_map(|key| goals::goal_of(goals, &format!("{kpi}:{key}"), today))
        .map(|g| Against {
            goal: Some(g.id.clone()),
            target: g.target,
            higher_is_better: g.up,
            deadline: Some(g.deadline.clone()),
        })
}

/// The feature `key` of the map `m` (version `version`) over the days that
/// `f` asks for ([`Window::Range`]), else the last [`DAYS`] whole days.
/// `stored` holds the goals of the project; none when they could not be
/// read.
///
/// # Errors
/// An unknown feature, a period that is not allowed, or no query runs.
pub async fn read(
    q: &QueryEngine,
    project: &str,
    (m, version): (&FeatureMap, i64),
    key: &str,
    f: &Filters,
    stored: Option<&[Goal]>,
) -> Result<Trend> {
    let feature = m
        .current_key(key)
        .and_then(|k| m.features.iter().find(|x| x.key == k))
        .ok_or(EngineError::InvalidFilter("no such feature in the map"))?;
    let now = crate::period::clock();
    let q = &q.with_params(&f.params()?);
    let daily = q.daily(project).await?;
    let mut f = f.clone();
    if !matches!(f.window, Window::Range { .. }) {
        let today = now
            .with_timezone(&crate::board_range::zone(&f.tz)?)
            .date_naive();
        f.window = Window::Range {
            from: today - Duration::days(DAYS),
            to: today - Duration::days(1),
        };
    }
    let f = &f.on_days_of(daily);
    let Window::Range { from, to } = f.window else {
        return Err(EngineError::InvalidFilter("window"));
    };
    let p = &Periods::of(&f.tz, from, to, now)?;
    let read = Read {
        q,
        project,
        version,
        f,
        p,
        key: &feature.key,
        src: source(Some(m)),
        role: lookups(m).0,
        each_day: daily.on(),
    };
    let finished = async {
        match feature.success.as_deref() {
            Some(event) => read.finished(event).await.map(Some),
            None => Ok(None),
        }
    };
    // The pages first: the errors and the performance are both read on them.
    let on_pages = async {
        let pages = read.pages().await?;
        Ok::<_, EngineError>(futures::join!(
            read.errors(&pages),
            read.performance(&pages)
        ))
    };
    let (used, finished, on_pages) = futures::join!(read.used(), finished, on_pages);
    let (errors, performance) = match on_pages {
        Ok((errors, performance)) => (errors.ok(), performance.ok()),
        Err(_) => (None, None),
    };
    let mut unread = Vec::new();
    let goals = stored.unwrap_or_else(|| {
        unread.push(Part::Goals);
        &[]
    });
    let today = now.date_naive();
    let day = |d: &NaiveDate| d.format("%Y-%m-%d").to_string();
    let mut out = Trend {
        key: feature.key.clone(),
        name: feature.name.clone(),
        environment: f.environment.clone(),
        days: p.days.iter().filter(|d| **d >= from).map(day).collect(),
        days_before: p.days.iter().filter(|d| **d < from).map(day).collect(),
        ..Trend::default()
    };
    match (used, finished) {
        (Ok(used), finished) => {
            let people = |n: &[Counted]| -> Vec<Option<f64>> {
                n.iter().map(|x| Some(x.0 as f64)).collect()
            };
            let mean = |s: Span, n: Counted| Some(s.mean(daily, n.0) as f64);
            out.users = Some(Measure {
                value: mean(p.current, used.now),
                before: mean(p.previous, used.before),
                daily: people(&used.daily),
                daily_before: people(&used.daily_before),
                ..Measure::default()
            });
            out.share = Some(used.measure(goal_on(goals, "feature_adoption", feature, today)));
            match finished {
                Ok(done) => {
                    out.finished = done.map(|d| {
                        d.out_of(&used)
                            .measure(goal_on(goals, "success", feature, today))
                    });
                }
                Err(_) => unread.push(Part::Finished),
            }
        }
        (Err(_), _) => unread.push(Part::Users),
    }
    match errors {
        Some(e) => {
            // The map sets the share without an error: the same bar, turned.
            let target = feature.targets.error_free_sessions.map(|t| Against {
                goal: None,
                target: 1.0 - t,
                higher_is_better: false,
                deadline: None,
            });
            out.error_sessions = Some(e.measure(target));
        }
        None => unread.push(Part::ErrorSessions),
    }
    match performance {
        Some(p) => out.performance = Some(p.measure(None)),
        None => unread.push(Part::Performance),
    }
    out.unread = unread;
    Ok(out)
}

/// Who finished, before it is known who used it.
#[derive(Debug, Clone, Default)]
struct Done {
    now: i64,
    before: i64,
    daily: Vec<i64>,
    daily_before: Vec<i64>,
}

impl Done {
    /// These people out of those of `used`.
    fn out_of(&self, used: &Pairs) -> Pairs {
        let each = |done: &[i64], used: &[Counted]| -> Vec<Counted> {
            let pairs = done.iter().zip(used);
            pairs.map(|(k, (n, _))| (*k, *n)).collect()
        };
        Pairs {
            now: (self.now, used.now.0),
            before: (self.before, used.before.0),
            daily: each(&self.daily, &used.daily),
            daily_before: each(&self.daily_before, &used.daily_before),
        }
    }
}

/// What the reads share.
struct Read<'a> {
    q: &'a QueryEngine,
    project: &'a str,
    version: i64,
    f: &'a Filters,
    p: &'a Periods,
    key: &'a str,
    /// The events, with the map's roles and features.
    src: String,
    /// The canonical role of a raw `role`.
    role: String,
    /// With anonymous users, a person counts once a day over a period too.
    each_day: bool,
}

impl Read<'_> {
    /// The users of the feature out of the active ones. One row per person
    /// and day; `first` marks each person's first day of a period, so one
    /// scan gives the days and the periods.
    async fn used(&self) -> Result<Pairs> {
        let (p, k) = (self.p, lit(self.key)?);
        let rolled = p.rolled(self.q, self.project, "person_day", self.version);
        let people = People {
            src: &self.src,
            role: self.role.clone(),
            // These rows leave the tasks out.
            task: "false",
            rolled: rolled.await?,
            now: p.now,
        };
        let sql = format!(
            "SELECT date, count(*) AS active, sum(used) AS used, \
             sum(first) AS new_active, sum(first * ever) AS new_used FROM \
             (SELECT date, used, max(used) OVER (PARTITION BY distinct_id, cur) AS ever, \
              CASE WHEN row_number() OVER (PARTITION BY distinct_id, cur ORDER BY date) = 1 \
              THEN 1 ELSE 0 END AS first FROM \
              (SELECT distinct_id, date, date >= '{from}' AS cur, max(used) AS used FROM \
               (SELECT distinct_id, CAST(day AS VARCHAR) AS date, \
                CASE WHEN feature = {k} THEN 1 ELSE 0 END AS used \
                FROM {rows} WHERE {USER}) AS r \
               GROUP BY distinct_id, date) AS d) AS w GROUP BY date",
            from = p.from.format("%Y-%m-%d"),
            rows = people.days_in(self.f, p.both, true)?,
        );
        let rows = self.q.sql(self.project, &sql).await?.rows;
        let n = |r: Option<&Map<String, Value>>, col: &str| r.map_or(0, |r| int(r, col));
        let (daily_before, daily) = p.each(&rows, |r| (n(r, "used"), n(r, "active")));
        let (new_before, new) = p.each(&rows, |r| (n(r, "new_used"), n(r, "new_active")));
        let (now, before) = if self.each_day {
            (sum(&daily), sum(&daily_before))
        } else {
            (sum(&new), sum(&new_before))
        };
        Ok(Pairs {
            now,
            before,
            daily,
            daily_before,
        })
    }

    /// Who reached the success event `event`, per day and per period.
    async fn finished(&self, event: &str) -> Result<Done> {
        let p = self.p;
        let rows = SuccessRows {
            src: &self.src,
            role: self.role.clone(),
            rolled: p
                .rolled(self.q, self.project, "success_day", self.version)
                .await?,
            now: p.now,
        };
        let wanted = format!("event = {}", lit(event)?);
        // A period at a time: the day they share is read from its events,
        // cut where the period starts.
        let of = |span: Span| -> Result<String> {
            Ok(format!(
                "SELECT date, count(*) AS n, sum(first) AS people FROM \
                 (SELECT date, CASE WHEN row_number() OVER \
                  (PARTITION BY distinct_id ORDER BY date) = 1 THEN 1 ELSE 0 END AS first FROM \
                  (SELECT DISTINCT distinct_id, \
                   CAST(CAST({at} AS DATE) AS VARCHAR) AS date \
                   FROM {rows} WHERE {USER}) AS d) AS w GROUP BY date",
                at = self.f.local("first_ts")?,
                rows = rows.rows_in(self.f, span, &wanted)?,
            ))
        };
        let (now, before) = (of(p.current)?, of(p.previous)?);
        let (now, before) = futures::try_join!(
            self.q.sql(self.project, &now),
            self.q.sql(self.project, &before)
        )?;
        let col = |r: Option<&Map<String, Value>>, col: &str| r.map_or(0, |r| int(r, col));
        let total = if self.each_day { "n" } else { "people" };
        let whole = |rows: &[Map<String, Value>]| rows.iter().map(|r| int(r, total)).sum::<i64>();
        Ok(Done {
            now: whole(&now.rows),
            before: whole(&before.rows),
            daily: p.each(&now.rows, |r| col(r, "n")).1,
            daily_before: p.each(&before.rows, |r| col(r, "n")).0,
        })
    }

    /// The routes of its pages, as SQL literals.
    async fn pages(&self) -> Result<Vec<String>> {
        let (q, f) = (self.q, self.f);
        crate::feature_health::read::pages(q, self.project, &self.src, f, self.key, false)
            .await?
            .iter()
            .map(|(page, _)| lit(page))
            .collect()
    }

    /// The visits that did well on `pages` out of those measured there. A
    /// visit over midnight counts on both days, and once in a period, with
    /// its worst values of that day or of that period.
    async fn performance(&self, pages: &[String]) -> Result<Pairs> {
        if pages.is_empty() {
            let none = |n: usize| vec![Counted::default(); n];
            let current = self.p.days.iter().filter(|d| **d >= self.p.from).count();
            return Ok(Pairs {
                daily: none(current),
                daily_before: none(self.p.days.len() - current),
                ..Pairs::default()
            });
        }
        let (p, f) = (self.p, self.f);
        // One group per visit and day, and one per visit and period: the
        // rows of the second have no day.
        let sql = format!(
            "SELECT date, cur, count(*) AS visits, \
             sum(CASE WHEN {good} THEN 1 ELSE 0 END) AS good FROM \
             (SELECT session_id, date, cur, {worst} FROM \
              (SELECT session_id, date, date >= '{from}' AS cur, event, vital_name, \
                      vital_value, vital_render_delay FROM \
               (SELECT session_id, CAST(CAST({at} AS DATE) AS VARCHAR) AS date, event, \
                       vital_name, vital_value, vital_render_delay FROM {src} \
                WHERE {w} AND event = '$vital' AND session_id IS NOT NULL \
                AND {ROUTE_SQL} IN ({l})) AS e) AS d \
              GROUP BY GROUPING SETS ((session_id, date, cur), (session_id, cur))) AS v \
             WHERE {MEASURED} GROUP BY date, cur",
            good = good_sql(),
            worst = openlens_query::visit_vitals_sql(),
            from = p.from.format("%Y-%m-%d"),
            at = f.local("timestamp")?,
            src = self.src,
            w = f.clause_span(p.both, p.now)?,
            l = pages.join(", "),
        );
        let rows = self.q.sql(self.project, &sql).await?.rows;
        let pair = |r: &Map<String, Value>| (int(r, "good"), int(r, "visits"));
        let whole = |cur: bool| {
            rows.iter()
                .find(|r| text(r, "date").is_none() && r.get("cur") == Some(&Value::Bool(cur)))
                .map_or_else(Counted::default, pair)
        };
        let (daily_before, daily) = p.each(&rows, |r| r.map_or_else(Counted::default, pair));
        Ok(Pairs {
            now: whole(true),
            before: whole(false),
            daily,
            daily_before,
        })
    }

    /// The sessions with an error on the feature, or on `pages`, out of those
    /// that used it. A session over midnight counts on both days, and once in
    /// a period.
    async fn errors(&self, pages: &[String]) -> Result<Pairs> {
        let (p, f, k) = (self.p, self.f, lit(self.key)?);
        let rolled = p
            .rolled(self.q, self.project, "session_feature_day", self.version)
            .await?;
        let on = if pages.is_empty() {
            format!("feature = {k}")
        } else {
            format!("(feature = {k} OR {ROUTE_SQL} IN ({}))", pages.join(", "))
        };
        let (skip, rolled) = board_people::split_span(&rolled, p.now, p.both, f, &self.role);
        let w = f.clause_span(p.both, p.now)?;
        let src = &self.src;
        let columns = "session_id, date AS day, count(*) AS events, \
                       min(timestamp) AS first_ts, max(timestamp) AS last_ts";
        let mut used = format!(
            "SELECT {columns} FROM {src} WHERE {w}{skip} AND feature = {k} \
             AND session_id IS NOT NULL GROUP BY session_id, date"
        );
        if let Some(w) = rolled {
            used.push_str(&format!(
                " UNION ALL SELECT session_id, date AS day, events, first_ts, last_ts \
                 FROM session_feature_day WHERE {w} AND feature = {k}"
            ));
        }
        // The files are sorted by event: the errors are quick to find.
        let bad = format!(
            "SELECT {columns} FROM {src} WHERE {w} AND event = '$error' AND {on} \
             AND session_id IS NOT NULL GROUP BY session_id, date"
        );
        let ago = |secs| (p.now - Duration::seconds(secs)).date_naive();
        let on_days = |rows: &str| -> Result<String> {
            let days = (ago(p.both.start), ago(p.both.end));
            Ok(format!(
                "SELECT DISTINCT session_id, CAST(day AS VARCHAR) AS date FROM {}",
                board_people::on_local_days(f, days, "session_id", rows)?
            ))
        };
        let sql = format!(
            "SELECT date, count(*) AS sessions, sum(bad) AS errored, \
             sum(first) AS new_sessions, sum(first * ever) AS new_errored FROM \
             (SELECT date, bad, max(bad) OVER (PARTITION BY session_id, cur) AS ever, \
              CASE WHEN row_number() OVER (PARTITION BY session_id, cur ORDER BY date) = 1 \
              THEN 1 ELSE 0 END AS first FROM \
              (SELECT u.session_id, u.date, u.date >= '{from}' AS cur, \
               CASE WHEN b.session_id IS NULL THEN 0 ELSE 1 END AS bad \
               FROM ({used}) AS u LEFT JOIN ({bad}) AS b \
               ON b.session_id = u.session_id AND b.date = u.date) AS d) AS w GROUP BY date",
            from = p.from.format("%Y-%m-%d"),
            used = on_days(&used)?,
            bad = on_days(&bad)?,
        );
        let rows = self.q.sql(self.project, &sql).await?.rows;
        let n = |r: Option<&Map<String, Value>>, col: &str| r.map_or(0, |r| int(r, col));
        let (daily_before, daily) = p.each(&rows, |r| (n(r, "errored"), n(r, "sessions")));
        let (before, now) = p.each(&rows, |r| (n(r, "new_errored"), n(r, "new_sessions")));
        Ok(Pairs {
            now: sum(&now),
            before: sum(&before),
            daily,
            daily_before,
        })
    }
}

/// The pairs added up.
fn sum(pairs: &[Counted]) -> Counted {
    pairs.iter().fold((0, 0), |(k, n), (a, b)| (k + a, n + b))
}
