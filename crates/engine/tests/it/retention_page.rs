//! People › Retention counts from two shared scans what each of its blocks
//! counted with a query of its own (D-328). The queries of v0.19.1 are kept
//! here, over the events and for the people that these numbers follow
//! (D-322): the two must give the same numbers, whatever the filters and the
//! time zone, and wherever a day is read from.

use std::collections::BTreeMap;
use std::path::Path;

use openlens_engine::rhythm::{self, Cadence, Interval};
use openlens_engine::rollups::day_features;
use openlens_engine::use_shape::{self, Ask, Shape};
use openlens_engine::{churn, retention_cohorts, source};
use openlens_featuremap::FeatureMap;
use openlens_query::{INTERACTION, Reads};
use openlens_storage::rollup;
use serde_json::{Map, Value};

use super::churn_rollup::{drop_events, rolled_with, strip_interactions};
use super::lifecycle::store;
use super::vitals::copy;
use super::*;

type Row = Map<String, Value>;

/// Each period: its name, its days, and how many of them have their change.
const PERIODS: [(Cadence, &str, i64, i64); 3] = [
    (Cadence::Daily, "week", 7, 12),
    (Cadence::Weekly, "month", 28, 5),
    (Cadence::Monthly, "quarter", 84, 2),
];

/// The one daily table that the page reads.
const PEOPLE: Option<&[&str]> = Some(&["person_day"]);

fn num(r: &Row, k: &str) -> i64 {
    r.get(k).and_then(Value::as_i64).unwrap_or(0)
}

fn epoch_day(t: &str) -> String {
    format!("CAST(floor(date_part('epoch', {t}) / 86400) AS BIGINT)")
}

/// The blocks as v0.19.1 read them, from the events alone.
struct Before<'a> {
    q: &'a QueryEngine,
    map: Option<&'a FeatureMap>,
    f: &'a Filters,
}

impl Before<'_> {
    async fn rows(&self, sql: &str) -> Vec<Row> {
        self.q.sql("p", sql).await.unwrap().rows
    }

    /// `FROM` the events of the last `days` days that the filters keep.
    fn events(&self, days: i64) -> String {
        let f = self.f;
        let mut from = format!(
            "FROM {} WHERE timestamp >= now() - INTERVAL '{days} days' AND environment = '{}'",
            source(self.map),
            f.environment
        );
        for (column, value) in [("role", &f.role), ("release", &f.release)] {
            if let Some(v) = value {
                from.push_str(&format!(" AND {column} = '{v}'"));
            }
        }
        if !f.internal {
            from.push_str(" AND NOT is_internal(distinct_id)");
        }
        from
    }

    fn local(&self, t: &str) -> String {
        if self.f.tz == "UTC" {
            return t.to_owned();
        }
        format!(
            "to_local_time(arrow_cast({t}, 'Timestamp(Microsecond, Some(\"{}\"))'))",
            self.f.tz
        )
    }

    /// The cohorts: their week, their people, and how many came back 1, 2 …
    /// 7 weeks after.
    async fn cohorts(&self) -> BTreeMap<String, [i64; 8]> {
        let now = self.local("now()");
        let week = |t: &str| {
            format!(
                "CAST(floor((date_part('epoch', {t}) - date_part('epoch', date_trunc('week', {now}))) \
                 / 604800) AS BIGINT) + 14"
            )
        };
        let sql = format!(
            "WITH u AS (SELECT distinct_id, min(first_ts) AS seen, \
                      bit_or((1 << ({first})) | (1 << ({last}))) AS weeks FROM \
                    (SELECT distinct_id, min(timestamp) AS first_ts, max(timestamp) AS last_ts \
                     {events} GROUP BY distinct_id, date) AS people \
                    WHERE is_followed(distinct_id) GROUP BY distinct_id), \
             fs AS (SELECT {came} AS came, u.weeks AS weeks \
                    FROM u LEFT JOIN persons p ON u.distinct_id = p.person), \
             a AS (SELECT date_trunc('week', came) AS cw, weeks >> ({cohort}) AS since FROM fs \
                   WHERE came >= date_trunc('week', {now}) - INTERVAL '49 days') \
             SELECT substr(CAST(cw AS VARCHAR), 1, 10) AS week, since, count(*) AS users \
             FROM a GROUP BY cw, since",
            first = week(&self.local("first_ts")),
            last = week(&self.local("last_ts")),
            came = self.local("least(u.seen, p.first_seen)"),
            cohort = week("came"),
            events = self.events(90),
        );
        let mut out: BTreeMap<String, [i64; 8]> = BTreeMap::new();
        for r in self.rows(&sql).await {
            let cohort = out.entry(r["week"].as_str().unwrap().into()).or_default();
            for (k, n) in cohort.iter_mut().enumerate() {
                if k == 0 || (num(&r, "since") >> k) & 1 == 1 {
                    *n += num(&r, "users");
                }
            }
        }
        out
    }

    /// How long each new user stayed, and whether they left.
    async fn lives(&self) -> Vec<(i64, bool)> {
        let window = self.map.map_or(14, |m| i64::from(m.churn_days()));
        let cancel = match self.map.and_then(|m| m.churn_event.as_deref()) {
            Some(event) => format!("event = '{event}'"),
            None => "FALSE".to_owned(),
        };
        let today = Utc::now().timestamp().div_euclid(86_400);
        let first = format!("least(u.fd, {})", epoch_day("p.first_seen"));
        let sql = format!(
            "SELECT life, gone, count(*) AS n FROM \
             (SELECT CASE WHEN {first} >= {today} - 89 THEN u.ld - {first} END AS life, \
              CASE WHEN {today} - u.ld > {window} OR u.cancelled > 0 THEN 1 ELSE 0 END AS gone \
              FROM persons p RIGHT JOIN \
              (SELECT distinct_id, {fd} AS fd, {ld} AS ld, \
               max(CASE WHEN {cancel} THEN 1 ELSE 0 END) AS cancelled \
               {events} AND is_followed(distinct_id) AND ({INTERACTION} OR {cancel}) \
               GROUP BY distinct_id) AS u ON p.person = u.distinct_id) AS l \
             WHERE life IS NOT NULL GROUP BY life, gone",
            fd = epoch_day(&format!("min(CASE WHEN {INTERACTION} THEN timestamp END)")),
            ld = epoch_day(&format!("max(CASE WHEN {INTERACTION} THEN timestamp END)")),
            events = self.events(90),
        );
        let mut out = Vec::new();
        for r in self.rows(&sql).await {
            let users = usize::try_from(num(&r, "n")).unwrap();
            let life = (num(&r, "life"), num(&r, "gone") > 0);
            out.extend(std::iter::repeat_n(life, users));
        }
        out
    }

    /// One row per person, role, feature and day over the last `days` days.
    fn days(&self, days: i64) -> String {
        format!(
            "SELECT distinct_id, role, feature, {day} AS day {events} \
             AND is_followed(distinct_id) AND {INTERACTION} \
             GROUP BY distinct_id, role, feature, date",
            day = epoch_day("min(timestamp)"),
            events = self.events(days),
        )
    }

    /// The interval of the app (no key) and of each feature.
    async fn intervals(&self) -> BTreeMap<Option<String>, Interval> {
        let sql = format!(
            "WITH x AS (SELECT unnest(make_array(CAST('' AS VARCHAR), \
                   CAST('=' || feature AS VARCHAR))) AS k, distinct_id, day FROM ({rows}) d), \
             u AS (SELECT k, distinct_id, count(DISTINCT day) AS days, min(day) AS a, max(day) AS b \
                   FROM x WHERE k IS NOT NULL GROUP BY k, distinct_id), \
             g AS (SELECT k, CASE WHEN days >= {least} \
                     THEN CAST(b - a AS DOUBLE) / CAST(days - 1 AS DOUBLE) END AS gap FROM u), \
             h AS (SELECT k, gap, count(*) AS people, count(gap) AS timed FROM g GROUP BY k, gap), \
             r AS (SELECT k, gap, timed, \
                     CAST(sum(people) OVER (PARTITION BY k) AS BIGINT) AS used_by, \
                     CAST(sum(timed) OVER (PARTITION BY k) AS BIGINT) AS n, \
                     CAST(sum(timed) OVER (PARTITION BY k ORDER BY gap NULLS FIRST \
                       ROWS BETWEEN UNBOUNDED PRECEDING AND CURRENT ROW) AS BIGINT) AS upto FROM h), \
             c AS (SELECT k, gap, used_by, n, upto - timed AS below, upto, \
                     greatest(CAST(floor(CAST(n AS DOUBLE) / 2.0 \
                       - 0.98 * sqrt(CAST(n AS DOUBLE))) AS BIGINT), 1) AS lo FROM r) \
             SELECT k, used_by, CAST(gap AS VARCHAR) AS gap, below, upto, n, lo FROM c",
            rows = self.days(90),
            least = rhythm::MIN_ACTIVE_DAYS,
        );
        let mut by: BTreeMap<String, Vec<Row>> = BTreeMap::new();
        for r in self.rows(&sql).await {
            by.entry(r["k"].as_str().unwrap().into())
                .or_default()
                .push(r);
        }
        by.into_iter()
            .map(|(k, rs)| {
                let (n, lo) = (num(&rs[0], "n"), num(&rs[0], "lo"));
                let at = |rank: i64| {
                    rs.iter()
                        .find(|r| num(r, "below") < rank && rank <= num(r, "upto"))
                        // As text: a number read from JSON can lose its last digit.
                        .map_or(0.0, |r| r["gap"].as_str().unwrap().parse().unwrap())
                };
                let median = f64::midpoint(at((n + 1) / 2), at(n / 2 + 1));
                let used_by = num(&rs[0], "used_by");
                let i = Interval::new(used_by, n, median, at(lo), at(n + 1 - lo));
                (k.strip_prefix('=').map(str::to_owned), i)
            })
            .collect()
    }

    /// Per period of `n` days, 0 the last one: active, stayed, back, and gone
    /// in the next one.
    async fn growth(&self, n: i64, count: i64) -> BTreeMap<i64, [i64; 4]> {
        let today = Utc::now().timestamp().div_euclid(86_400);
        let periods: Vec<String> = (0..=count).map(|p| p.to_string()).collect();
        let sql = format!(
            "WITH d AS (SELECT distinct_id AS who, ({today} - 1 - day) / {n} AS p FROM ({rows}) r \
                        WHERE day < {today} AND day >= {first}), \
             a AS (SELECT who, bit_or(1 << p) AS used, max(p) AS oldest FROM d GROUP BY who), \
             b AS (SELECT a.used AS used, \
                     coalesce(s.first < {today} - {n} * (a.oldest + 1), false) AS earlier FROM a \
                   LEFT JOIN (SELECT person, {signed} AS first FROM persons) s ON a.who = s.person), \
             c AS (SELECT used, earlier, count(*) AS people FROM b GROUP BY used, earlier), \
             e AS (SELECT used, earlier, people, unnest(make_array({periods})) AS p FROM c), \
             g AS (SELECT p, people, earlier, (used >> p) & 1 AS here, used >> (p + 1) AS older, \
                     CASE WHEN p = 0 THEN 0 ELSE (used >> (p - 1)) & 1 END AS newer FROM e) \
             SELECT p, sum(people) AS active, \
                    sum(CASE WHEN (older & 1) = 1 THEN people ELSE 0 END) AS stayed, \
                    sum(CASE WHEN (older & 1) = 0 AND (older > 0 OR earlier) \
                          THEN people ELSE 0 END) AS back, \
                    sum(CASE WHEN newer = 0 THEN people ELSE 0 END) AS gone \
             FROM g WHERE here = 1 GROUP BY p",
            rows = self.days(n * (count + 1) + 1),
            first = today - n * (count + 1),
            signed = epoch_day("COALESCE(signed_up, first_seen)"),
            periods = periods.join(", "),
        );
        let rows = self.rows(&sql).await;
        rows.iter()
            .map(|r| {
                let of = ["active", "stayed", "back", "gone"].map(|k| num(r, k));
                (num(r, "p"), of)
            })
            .collect()
    }

    /// How many were active on 1, 2 … `n` days: of everyone (no key), and of
    /// the roles (`r`) and features (`f`) with the most people.
    async fn curves(&self, n: i64) -> BTreeMap<String, Vec<i64>> {
        let today = Utc::now().timestamp().div_euclid(86_400);
        let sql = format!(
            "WITH x AS (SELECT unnest(make_array(CAST('' AS VARCHAR), CAST('r' || role AS VARCHAR), \
                   CAST('f' || feature AS VARCHAR))) AS k, distinct_id, day FROM ({rows}) d \
                        WHERE day < {today} AND day >= {today} - {n}), \
             g AS (SELECT k, distinct_id, count(DISTINCT day) AS days FROM x \
                   WHERE k IS NOT NULL GROUP BY k, distinct_id), \
             h AS (SELECT k, days, count(*) AS n FROM g GROUP BY k, days), \
             t AS (SELECT k, days, n, sum(n) OVER (PARTITION BY k) AS people FROM h), \
             r AS (SELECT k, days, n, people, \
                     dense_rank() OVER (PARTITION BY substr(k, 1, 1) ORDER BY people DESC, k) AS place \
                   FROM t WHERE k = '' OR people >= {least}) \
             SELECT k, days, n FROM r WHERE place <= 12",
            rows = self.days(n + 1),
            least = use_shape::MIN_PEOPLE,
        );
        let mut out: BTreeMap<String, Vec<i64>> = BTreeMap::new();
        for r in self.rows(&sql).await {
            let k = r["k"].as_str().unwrap().to_owned();
            let days = usize::try_from(num(&r, "days")).unwrap();
            let curve = out
                .entry(k)
                .or_insert_with(|| vec![0; usize::try_from(n).unwrap()]);
            curve[days - 1] += num(&r, "n");
        }
        out
    }
}

/// Everything the queries of v0.19.1 said.
struct Told {
    cohorts: BTreeMap<String, [i64; 8]>,
    lives: Vec<(i64, bool)>,
    intervals: BTreeMap<Option<String>, Interval>,
    growth: Vec<BTreeMap<i64, [i64; 4]>>,
    curves: Vec<BTreeMap<String, Vec<i64>>>,
}

async fn told(q: &QueryEngine, map: Option<&FeatureMap>, f: &Filters) -> Told {
    let before = Before { q, map, f };
    let (mut growth, mut curves) = (Vec::new(), Vec::new());
    for (_, _, n, count) in PERIODS {
        growth.push(before.growth(n, count).await);
        curves.push(before.curves(n).await);
    }
    Told {
        cohorts: before.cohorts().await,
        lives: before.lives().await,
        intervals: before.intervals().await,
        growth,
        curves,
    }
}

/// The shape of use of `period`, with the curves of the roles and features.
async fn shape(
    q: &QueryEngine,
    map: Option<(&FeatureMap, i64)>,
    f: &Filters,
    period: Option<Cadence>,
) -> Shape {
    let ask = Ask {
        period,
        groups: true,
        ..Ask::default()
    };
    let shape = use_shape::read(q, "p", map, f, ask).await.unwrap();
    shape.unwrap()
}

/// Check that the blocks read from `q` say what was `told`. The days that are
/// said not to be counted per feature.
async fn check(
    q: &QueryEngine,
    map: Option<(&FeatureMap, i64)>,
    f: &Filters,
    told: &Told,
    on: &str,
) -> Vec<String> {
    let on = &format!("{on}, {f:?}, map: {}", map.is_some());
    let cohorts = retention_cohorts(q, "p", f, map).await.unwrap();
    let expected: Vec<(String, i64)> = told
        .cohorts
        .iter()
        .map(|(week, of)| (week.clone(), of[0]))
        .collect();
    let people: Vec<(String, i64)> = cohorts.iter().map(|c| (c.week.clone(), c.users)).collect();
    assert_eq!(people, expected, "the cohorts on {on}");
    for (i, (row, of)) in cohorts
        .iter()
        .rev()
        .zip(told.cohorts.values().rev())
        .enumerate()
    {
        assert!(row.weeks.len() >= i, "{} on {on}", row.week);
        for (k, share) in row.weeks.iter().enumerate() {
            let before = of[k + 1] as f64 / of[0] as f64;
            assert_eq!(*share, before, "{} after {} on {on}", row.week, k + 1);
        }
    }

    let stay = churn::stay(q, "p", map.map(|(m, _)| m), f).await.unwrap();
    assert_eq!(stay.users, told.lives.len() as i64, "users on {on}");
    let at: Vec<i64> = stay.survival.iter().map(|(day, _)| *day).collect();
    assert_eq!(stay.survival, churn::survival(&told.lives, &at), "on {on}");

    let r = rhythm::read(q, "p", map, f, true).await.unwrap();
    let nobody = Interval::new(0, 0, 0.0, 0.0, 0.0);
    let app = told.intervals.get(&None).unwrap_or(&nobody);
    assert_eq!(&r.app, app, "the rhythm on {on}");
    let of: BTreeMap<Option<String>, Interval> = r
        .features
        .into_iter()
        .map(|x| (Some(x.key), x.interval))
        .collect();
    let mut expected = told.intervals.clone();
    expected.remove(&None);
    assert_eq!(of, expected, "the rhythm per feature on {on}");

    for (i, (period, name, ..)) in PERIODS.into_iter().enumerate() {
        let s = shape(q, map, f, Some(period)).await;
        let at = |p: usize| {
            let of = told.growth[i].get(&(p as i64));
            of.copied().unwrap_or_default()
        };
        for (p, g) in s.growth.iter().rev().enumerate() {
            let ([active, stayed, back, _], [before, _, _, gone]) = (at(p), at(p + 1));
            assert_eq!(
                (g.active, g.stayed, g.back, g.before, g.left),
                (active, stayed, back, before, gone),
                "the {name} {p} before the last one on {on}"
            );
        }
        let (first, all) = (s.growth.len(), PERIODS[i].3 as usize);
        assert!((first..=all).all(|p| at(p)[0] == 0 || p == first), "{on}");
        let mut curves: BTreeMap<String, Vec<i64>> = BTreeMap::new();
        if s.people > 0 {
            curves.insert(String::new(), s.active_days);
        }
        for (kind, groups) in [("r", s.roles), ("f", s.features)] {
            curves.extend(
                groups
                    .into_iter()
                    .map(|g| (format!("{kind}{}", g.key), g.active_days)),
            );
        }
        assert_eq!(
            curves, told.curves[i],
            "the active days of a {name} on {on}"
        );
    }
    r.unavailable_days
}

fn map() -> FeatureMap {
    parse(
        "churn_event: bye\nchurn_after_days: 10\n\
         roles:\n  - key: staff\n    match: [admin, ROLE_X]\n\
         features:\n  - key: report\n    name: Report\n    entry: { routes: ['/report'] }\n",
    )
    .map
    .unwrap()
}

/// People who come every day, week or month for half a year, and the events
/// that identified them. One in four was a visitor at first; some are of the
/// team; others never signed in, or did so anonymously. The same ones at each
/// run.
fn planted() -> (Vec<Event>, Vec<Event>) {
    let mut seed = 7_u64;
    let mut draw = move |n: i64| {
        seed = seed
            .wrapping_mul(6_364_136_223_846_793_005)
            .wrapping_add(1_442_695_040_888_963_407);
        i64::try_from((seed >> 33) % u64::try_from(n).unwrap()).unwrap()
    };
    let (mut events, mut sign_ins) = (Vec::new(), Vec::new());
    for i in 0..70_i64 {
        let every = [1, 2, 3, 7, 7, 12, 30][usize::try_from(draw(7)).unwrap()];
        // Many came in the weeks that the cohorts show.
        let first = if i % 2 == 0 { draw(60) } else { draw(175) };
        let last = if i % 3 == 0 { draw(first + 1) } else { 0 };
        let signs_in = i % 9 != 8;
        let (person, visitor) = (format!("u{i}"), format!("anon-{i}"));
        let signed_in = if i % 4 == 0 { first - every } else { first };
        let role = ["member", "admin", "ROLE_X", ""][usize::try_from(draw(4)).unwrap()];
        let mut at = first;
        while at >= last {
            let who = if signs_in && at <= signed_in {
                &person
            } else {
                &visitor
            };
            // Never near the hour of the test, where the 90 days are cut.
            let start = at * 24 * 60 + 60 + draw(1_200);
            for k in 0..=draw(3) {
                let event = match draw(12) {
                    0 => "$vital",
                    1 => "$error",
                    2 => "saved",
                    3 if i % 5 == 0 => "bye",
                    4 => "$click",
                    _ => "$pageview",
                };
                let feature = format!("f{:02}", draw(15));
                let e = E {
                    user: who,
                    role: if draw(8) == 0 { "member" } else { role },
                    session: who,
                    event,
                    mins_ago: start + k,
                    feature: (draw(4) > 0).then_some(feature.as_str()),
                    release: if at > 40 { "v1" } else { "v2" },
                    props: "{}",
                };
                let mut e = mk(&e, events.len());
                e.role = e.role.filter(|r| !r.is_empty());
                if draw(5) == 0 {
                    e.path = Some("/report".into());
                }
                if draw(12) == 0 {
                    e.environment = "staging".into();
                }
                events.push(e);
            }
            // Beside another event: the days rolled up without it are the same.
            if signs_in && at <= signed_in && at > signed_in - every {
                let mut e = events.last().unwrap().clone();
                e.uuid = format!("sign-in-{i}");
                e.event = "$identify".into();
                e.feature = None;
                let mut said = vec![format!(r#""$anon_distinct_id":"{visitor}""#)];
                if i % 10 == 3 {
                    said.push(r#""$internal":true"#.into());
                }
                if i % 6 == 1 {
                    let created = Utc::now() - Duration::days(first + 40);
                    said.push(format!(r#""$created_at":"{}""#, created.to_rfc3339()));
                }
                e.properties = format!("{{{}}}", said.join(","));
                sign_ins.push(e);
            }
            at -= every;
        }
    }
    // Signed in and measured anonymously: another id each day, that is a
    // user's and that nothing follows (D-322).
    for day in 0..100_i64 {
        let who = format!("cku_{day:020x}");
        let e = E {
            user: &who,
            role: "",
            session: &who,
            event: "$pageview",
            mins_ago: day * 24 * 60 + 90,
            feature: Some("f00"),
            release: "v2",
            props: "{}",
        };
        let mut e = mk(&e, events.len());
        e.role = None;
        events.push(e);
    }
    (events, sign_ins)
}

fn append(root: &Path, evs: &[Event]) {
    let (mut w, _) = Writer::open(root, FlushPolicy::default()).unwrap();
    w.append(evs).unwrap();
    w.flush().unwrap();
}

/// The filters read: what each block can be asked for.
fn filters(role: &str) -> Vec<Filters> {
    let all = Filters::default;
    vec![
        all(),
        Filters {
            role: Some(role.into()),
            tz: "America/New_York".into(),
            ..all()
        },
        Filters {
            release: Some("v2".into()),
            tz: "Asia/Kathmandu".into(),
            ..all()
        },
        Filters {
            internal: true,
            tz: "Europe/Paris".into(),
            ..all()
        },
        Filters {
            environment: "staging".into(),
            tz: "Pacific/Auckland".into(),
            ..all()
        },
    ]
}

/// The blocks read from `events` and `sign_ins`, against the queries of
/// v0.19.1: from the events, from the daily tables of days whose events are
/// gone and that were rolled up before people signed in, with a day that has
/// no table, and from tables older than the interaction columns. `reads` says
/// which of these four the filter `i` of [`filters`] reads.
async fn compare(
    (events, sign_ins): &(Vec<Event>, Vec<Event>),
    (map, role): (Option<(&FeatureMap, i64)>, &str),
    reads: impl Fn(usize) -> std::ops::Range<usize>,
) {
    let every: Vec<Event> = events.iter().chain(sign_ins).cloned().collect();
    let (_all, on_events) = store(&every);
    let (first, _) = store(events);
    let (rolled, days) = rolled_with(first.path(), PEOPLE, &day_features(map)).await;
    let again = || {
        let to = tempfile::tempdir().unwrap();
        copy(rolled.path(), to.path());
        to
    };
    let (missing, older) = (again(), again());
    append(older.path(), sign_ins);
    strip_interactions(older.path());
    // The newest days come first: some three weeks ago.
    let without = days[20];
    let kept: Vec<_> = days.iter().copied().filter(|d| *d != without).collect();
    drop_events(rolled.path(), &days);
    drop_events(missing.path(), &kept);
    let tables = rollup::rollups_dir(missing.path(), "p").unwrap();
    std::fs::remove_dir_all(tables.join(format!("date={without}"))).unwrap();
    // Who signed in, and who left, are read from the events.
    for (root, gone) in [(&rolled, &days), (&missing, &kept)] {
        let mut back = sign_ins.clone();
        back.extend(
            events
                .iter()
                .filter(|e| e.event == "bye" && gone.contains(&e.timestamp.date_naive()))
                .cloned(),
        );
        append(root.path(), &back);
    }
    let engine = |root: &Path| QueryEngine::new(root, Limits::default()).keeping_long();
    let roots = [
        ("the events", on_events.clone().keeping_long()),
        ("the daily tables", engine(rolled.path())),
        ("a missing day", engine(missing.path())),
        ("older tables", engine(older.path())),
    ];
    for (i, f) in filters(role).into_iter().enumerate() {
        let read = &roots[reads(i)];
        if read.is_empty() {
            continue;
        }
        let told = told(&on_events, map.map(|(m, _)| m), &f).await;
        assert!(!told.cohorts.is_empty() && !told.lives.is_empty(), "{f:?}");
        assert!(told.intervals.len() > 3, "{f:?}");
        for (name, q) in read {
            let uncounted = check(q, map, &f, &told, name).await;
            assert!(uncounted.is_empty(), "{uncounted:?} on {name}, {f:?}");
        }
    }
}

/// Every way to read a day, for every filter, with a map and without one.
#[tokio::test]
#[ignore = "heavy: rolls up every closed day; run by `cargo xtask ci --heavy` (nightly, release tags)"]
async fn the_blocks_count_what_their_own_queries_did() {
    let planted = planted();
    let of_all = |i: usize| if i < 2 { 0..4 } else { 2..3 };
    compare(&planted, (Some((&map(), 3)), "staff"), of_all).await;
    let of_first = |i: usize| if i == 0 { 0..4 } else { 0..0 };
    compare(&planted, (None, "member"), of_first).await;
}

/// The same over 100 days, for the people of one role in New York: a missing
/// day is read from its events, the others from their tables.
#[tokio::test]
async fn the_blocks_of_a_role_in_another_zone_count_what_their_own_queries_did() {
    let (mut events, mut sign_ins) = planted();
    let since = Utc::now() - Duration::days(100);
    for of in [&mut events, &mut sign_ins] {
        of.retain(|e| e.timestamp > since);
    }
    let missing_day = |i: usize| if i == 1 { 2..3 } else { 0..0 };
    let map = map();
    compare(&(events, sign_ins), (Some((&map, 3)), "staff"), missing_day).await;
}

/// Someone erased is in none of the counts, and someone who withdrew only
/// since that day.
#[tokio::test]
async fn an_erasure_and_a_withdrawal_leave_the_same_people_everywhere() {
    // Nobody signs in: every visitor is a user, whatever is left on disk.
    let (mut events, _) = planted();
    let since = Utc::now() - Duration::days(100);
    events.retain(|e| e.timestamp > since);
    let (all, on_events) = store(&events);
    let (rolled, days) = rolled_with(all.path(), PEOPLE, &day_features(None)).await;
    drop_events(rolled.path(), &days);
    let q = QueryEngine::new(rolled.path(), Limits::default()).keeping_long();
    let f = Filters::default();
    let before = told(&on_events, None, &f).await;
    let uncounted = check(&q, None, &f, &before, "the daily tables").await;
    assert!(uncounted.is_empty(), "{uncounted:?}");

    let midnight = |days: i64| {
        let day = Utc::now().date_naive() - Duration::days(days);
        let at = day.and_hms_opt(0, 0, 0).unwrap().and_utc();
        at.timestamp_micros()
    };
    let people: openlens_storage::People = events
        .iter()
        .enumerate()
        .filter(|(n, _)| n % 40 == 0)
        .map(|(n, e)| {
            let until = if n % 80 == 0 { i64::MAX } else { midnight(12) };
            (e.distinct_id.clone(), until)
        })
        .collect();
    for root in [all.path(), rolled.path()] {
        openlens_storage::erase(root, "p", &people).unwrap();
    }
    // As the server does with every erasure.
    q.kept().forget("p");
    let after = told(&on_events, None, &f).await;
    assert_ne!(before.lives, after.lives);
    // The days whose only people were erased have an empty table, and are
    // said not to be counted: nobody is left there.
    check(&q, None, &f, &after, "the daily tables, after an erasure").await;
}

/// Eight people who come every week, for four weeks.
fn regulars() -> Vec<Event> {
    super::rhythm::regulars("w", 8, 7, 4, "report")
}

/// A closed day rolled up with an older feature map, whose events are gone,
/// counts the same people in every block of the page. What they used that day
/// depends on the map: it is not counted, and that is said.
#[tokio::test]
async fn the_four_blocks_agree_on_a_day_rolled_up_with_an_older_map() {
    let (dir, _) = store(&regulars());
    let map = map();
    let (rolled, days) = rolled_with(dir.path(), PEOPLE, &day_features(Some((&map, 1)))).await;
    drop_events(rolled.path(), &days);
    let q = QueryEngine::new(rolled.path(), Limits::default());
    let f = Filters::default();
    for version in [1, 2] {
        let m = Some((&map, version));
        let cohorts = retention_cohorts(&q, "p", &f, m).await.unwrap();
        let stay = churn::stay(&q, "p", Some(&map), &f).await.unwrap();
        let r = rhythm::read(&q, "p", m, &f, true).await.unwrap();
        let s = shape(&q, m, &f, None).await;
        let last = s.latest().unwrap();
        let of_page = [
            cohorts.iter().map(|c| c.users).sum::<i64>(),
            stay.users,
            r.app.used_by,
            r.app.sample,
            s.people,
            last.active,
        ];
        assert_eq!(of_page, [8; 6], "map {version}");
        assert_eq!(r.app.rhythm, Some(Cadence::Weekly), "map {version}");
        let feature = r.features.iter().find(|x| x.key == "report");
        let feature = feature.map(|x| x.interval.sample);
        let known = version == 1;
        assert_eq!(feature == Some(8), known, "map {version}: {feature:?}");
        assert_eq!(r.unavailable_days.is_empty(), known, "map {version}");
        assert_eq!(s.unavailable_days.is_empty(), known, "map {version}");
    }
    // The curve of a feature reads the last period: the days before it are
    // missing nowhere.
    let m = Some((&map, 2));
    let monthly = shape(&q, m, &f, Some(Cadence::Monthly)).await;
    let daily = shape(&q, m, &f, Some(Cadence::Daily)).await;
    let first = (Utc::now() - Duration::days(7)).date_naive().to_string();
    let (all, last) = (monthly.unavailable_days, daily.unavailable_days);
    assert!(all.iter().any(|d| *d < first), "{all:?}");
    assert!(last.iter().all(|d| *d >= first), "{last:?}");
}

/// A day rolled up before OpenLens kept when people were active, whose events
/// are gone, counts for who was there and not for who was active. The two
/// blocks that say who was active name it, whatever feature map it had.
#[tokio::test]
async fn a_day_that_counts_for_nobody_is_named() {
    let (dir, _) = store(&regulars());
    let map = map();
    let m = Some((&map, 1));
    let (rolled, days) = rolled_with(dir.path(), PEOPLE, &day_features(m)).await;
    let f = Filters::default();
    let engine = || QueryEngine::new(rolled.path(), Limits::default());
    let named = async |q: &QueryEngine| {
        let r = rhythm::read(q, "p", m, &f, true).await.unwrap();
        let s = shape(q, m, &f, None).await;
        assert!(
            r.uncounted_days
                .iter()
                .all(|d| r.unavailable_days.contains(d))
        );
        (r.app.sample, r.uncounted_days, s.uncounted_days)
    };
    // Its events are still there: it is read from them.
    strip_interactions(rolled.path());
    assert_eq!(named(&engine()).await, (8, Vec::new(), Vec::new()));

    drop_events(rolled.path(), &days);
    let q = engine();
    let (sample, rhythm, shape) = named(&q).await;
    assert_eq!(sample, 0);
    let mut all: Vec<String> = days.iter().map(ToString::to_string).collect();
    all.sort();
    assert_eq!(rhythm, all);
    // The curves read fewer days than the rhythm.
    assert!(!shape.is_empty() && all.ends_with(&shape), "{shape:?}");
    let cohorts = retention_cohorts(&q, "p", &f, m).await.unwrap();
    assert_eq!(cohorts.iter().map(|c| c.users).sum::<i64>(), 8);
}

/// The page reads the people once and the features once, on the server, for
/// all of its blocks.
#[tokio::test]
async fn the_page_scans_the_people_once_and_the_features_once() {
    let (dir, _) = store(&regulars());
    let (rolled, _) = rolled_with(dir.path(), PEOPLE, &day_features(None)).await;
    let reads = Reads::default();
    let q = QueryEngine::new(rolled.path(), Limits::default())
        .keeping_long()
        .noting(&reads);
    let f = Filters::default();
    let ask = Ask {
        groups: true,
        ..Ask::default()
    };
    let (cohorts, stay, rhythm, shape) = tokio::join!(
        retention_cohorts(&q, "p", &f, None),
        churn::stay(&q, "p", None, &f),
        rhythm::read(&q, "p", None, &f, true),
        use_shape::read(&q, "p", None, &f, ask),
    );
    assert!(cohorts.is_ok() && stay.is_ok() && rhythm.is_ok() && shape.is_ok());
    let sql: Vec<String> = reads.take().into_iter().map(|r| r.sql).collect();
    let scans = |of: &str| sql.iter().filter(|s| s.contains(of)).count();
    assert_eq!(scans("GROUPING SETS"), 1, "{sql:#?}");
    assert_eq!(scans("GROUP BY distinct_id, feature"), 1, "{sql:#?}");
    // Nothing else reads the people, but for the days that have a table.
    let others = sql
        .iter()
        .filter(|s| s.contains("person_day") && !s.contains("count(*) AS n"))
        .count();
    assert_eq!(others, 2, "{sql:#?}");
}
