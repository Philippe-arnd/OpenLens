//! What people did before they left, next to those who stayed (D-390): the
//! part of the churn report that reads the events of 90 days. It covers the
//! days that are over, so one count is good for a day. Every count of people
//! is made in SQL (#1184): the rows read follow the features, releases and
//! places, not the people, so no report is made on the part of them one read
//! returns.

use chrono::{DateTime, Utc};
use openlens_featuremap::FeatureMap;
use openlens_query::QueryEngine;

use super::light::{self, At};
use super::*;
use crate::errors::INTERRUPTED;
use crate::population::FOLLOWED;
use crate::{Filters, Result, int, source};

/// Releases and places listed at most, each the most users first.
const RELEASES: usize = 12;
const PLACES: usize = 10;
/// Releases and features listed for those who came back.
const BACK: usize = 8;
/// Features compared at most, the most early adopters first.
const FEATURES: usize = 1_000;

/// What the queries of one report share.
struct Scope {
    /// The event source.
    src: String,
    /// The window and the filters.
    w: String,
    today: NaiveDate,
    /// The churn window, in days.
    c: i64,
    /// Whether an event cancels, when the map has a `churn_event`.
    cancel: Option<String>,
    /// What tells who came back ([`crate::tasks::resurrected`]): any role and
    /// release over these days, and whether the filters keep a row.
    /// The time `away` days before the end of these days, in SQL.
    away: String,
    wherever: String,
    kept: &'static str,
}

impl Scope {
    /// The days that are over at `now`.
    fn of(map: Option<&FeatureMap>, f: &Filters, now: DateTime<Utc>) -> Result<Self> {
        let c = map.map_or(14, |m| i64::from(m.churn_days()));
        let at = At::midnight(now);
        let away = at.span(crate::tasks::days_for_returns(c));
        Ok(Self {
            src: source(map),
            w: f.clause_span(at.span(90), now)?,
            today: at.date(),
            c,
            cancel: map
                .and_then(|m| m.churn_event.as_deref())
                .map(|ev| crate::lit(ev).map(|ev| format!("event = {ev}")))
                .transpose()?,
            away: crate::before(now, away.start),
            wherever: crate::tasks::wherever(f).clause_span(away, now)?,
            kept: crate::tasks::kept_by(f),
        })
    }

    fn ago(&self, days: i64) -> NaiveDate {
        self.today - Duration::days(days)
    }

    /// `rows` (one per user, with `distinct_id` and `ld`, their last active
    /// day) with `cancelled` and `gone`, 0 or 1: [`life`]'s rule, in SQL.
    fn gone(&self, rows: &str) -> String {
        let (cancelled, join) = match &self.cancel {
            Some(cancel) => (
                "CASE WHEN x.cid IS NULL THEN 0 ELSE 1 END",
                format!(
                    " LEFT JOIN (SELECT DISTINCT distinct_id AS cid FROM {src} \
                     WHERE {w} AND {cancel}) x ON x.cid = t.distinct_id",
                    src = self.src,
                    w = self.w,
                ),
            ),
            None => ("0", String::new()),
        };
        format!(
            "SELECT t.*, {cancelled} AS cancelled, \
             CASE WHEN t.ld < '{start}' OR {cancelled} = 1 THEN 1 ELSE 0 END AS gone \
             FROM ({rows}) t{join}",
            start = self.ago(self.c),
        )
    }

    /// `rows` (one per user, with `distinct_id` and `seen`, their first day
    /// in the window) with `fd`, the day of their first visit ever: NULL when
    /// they were there before the window ([`WHOLE_DAYS`]).
    fn dated(&self, rows: &str) -> String {
        format!(
            "SELECT s.*, CASE WHEN first_day >= '{from}' THEN first_day END AS fd FROM \
             (SELECT w.*, least(w.seen, substr(CAST(p.first_seen AS VARCHAR), 1, 10)) AS first_day \
              FROM persons p RIGHT JOIN ({rows}) w ON p.person = w.distinct_id) s",
            from = self.ago(WHOLE_DAYS),
        )
    }

    /// One row per user: `ld`, `fd`, `cancelled` and `gone`.
    fn users(&self) -> String {
        self.gone(&self.dated(&format!(
            "SELECT distinct_id, min(date) AS seen, max(date) AS ld FROM {src} \
             WHERE {w} AND {FOLLOWED} AND {INTERACTION} GROUP BY distinct_id",
            src = self.src,
            w = self.w,
        )))
    }

    /// The users whose last return after a gap longer than the churn
    /// window is in the last 30 days: per release of that day, per feature
    /// of that day, and all of them, with their active days since. Who came
    /// back is told as in [`crate::tasks::resurrected`].
    fn back(&self) -> String {
        format!(
            "WITH d AS (SELECT distinct_id, date, max(CASE WHEN {kept} THEN 1 ELSE 0 END) AS kept, \
               max(CASE WHEN {kept} THEN release END) AS rel, \
               min(CASE WHEN {kept} THEN feature END) AS feat FROM {src} \
               WHERE {wherever} AND {FOLLOWED} AND {INTERACTION} GROUP BY distinct_id, date), \
             g AS (SELECT d.*, lag(date) OVER (PARTITION BY distinct_id ORDER BY date) AS prev FROM d), \
             h AS (SELECT g.*, max(CASE WHEN kept = 1 AND date >= '{since}' \
                 AND (CAST(date AS DATE) - CAST(prev AS DATE) > {c} \
                      OR (prev IS NULL AND p.first_seen < {away})) \
                 THEN date END) OVER (PARTITION BY distinct_id) AS back \
               FROM persons p RIGHT JOIN g ON p.person = g.distinct_id), \
             b AS (SELECT distinct_id, count(*) AS days, \
               max(CASE WHEN date = back THEN coalesce(rel, '(none)') END) AS rel, \
               max(CASE WHEN date = back THEN coalesce(feat, '(page)') END) AS feat FROM h \
               WHERE kept = 1 AND date >= back GROUP BY distinct_id) \
             SELECT rel, feat, n, days FROM (SELECT s.*, row_number() OVER \
               (PARTITION BY rel IS NULL, feat IS NULL ORDER BY n DESC, rel, feat) AS rk FROM \
               (SELECT rel, feat, count(*) AS n, sum(days) AS days FROM b \
                GROUP BY GROUPING SETS ((rel), (feat), ())) s) k \
             WHERE rk <= {BACK} ORDER BY n DESC, rel, feat",
            kept = self.kept,
            src = self.src,
            wherever = self.wherever,
            c = self.c,
            since = self.ago(30),
            away = self.away,
        )
    }

    /// Per feature, the users who arrived in the window [`EARLY_DAYS`] ago
    /// or more and used it in their first [`EARLY_DAYS`], and of them the
    /// churned.
    fn early(&self) -> String {
        format!(
            "SELECT a.feature, count(*) AS adopters, sum(p.gone) AS gone FROM \
             (SELECT distinct_id, feature, substr(CAST(min(timestamp) AS VARCHAR), 1, 10) AS d \
              FROM {src} WHERE {w} AND {FOLLOWED} AND feature IS NOT NULL \
              GROUP BY distinct_id, feature) a \
             JOIN ({users}) p ON a.distinct_id = p.distinct_id \
             WHERE p.fd <= '{old}' AND CAST(a.d AS DATE) - CAST(p.fd AS DATE) < {EARLY_DAYS} \
             GROUP BY a.feature ORDER BY adopters DESC, a.feature LIMIT {FEATURES}",
            src = self.src,
            w = self.w,
            users = self.users(),
            old = self.ago(EARLY_DAYS),
        )
    }

    /// The friction and the errors of the last active day, for those who
    /// left and those who stayed.
    ///
    /// A join holds its first side in memory: `l`, one row per user, never
    /// the events of the 90 days. The same in [`Self::last_seen`].
    fn friction(&self) -> String {
        let each = format!(
            "WITH l AS (SELECT distinct_id, max(date) AS ld FROM {src} \
               WHERE {w} AND {FOLLOWED} AND {INTERACTION} GROUP BY distinct_id) \
             SELECT e.distinct_id, max(l.ld) AS ld, \
                    max(CASE WHEN e.event = '$click' AND e.click_rage THEN 1 ELSE 0 END) AS rage, \
                    max(CASE WHEN e.event = '$request_failed' AND NOT e.intr THEN 1 ELSE 0 END) AS failed, \
                    max(CASE WHEN e.event = '$vital' AND e.vital_rating = 'poor' THEN 1 ELSE 0 END) AS slow, \
                    max(CASE WHEN e.event = '$request_failed' AND e.intr THEN 1 ELSE 0 END) AS interrupted, \
                    max(CASE WHEN e.event = '$error' THEN 1 ELSE 0 END) AS errors \
             FROM l JOIN (SELECT distinct_id, event, click_rage, vital_rating, {INTERRUPTED} AS intr, date \
                   FROM {src} WHERE {w}) e \
             ON e.distinct_id = l.distinct_id AND e.date = l.ld GROUP BY e.distinct_id",
            src = self.src,
            w = self.w,
        );
        format!(
            "SELECT gone, count(*) AS n, sum(rage) AS rage, sum(failed) AS failed, \
             sum(slow) AS slow, sum(interrupted) AS interrupted, \
             sum(errors) AS errors FROM ({}) f GROUP BY gone",
            self.gone(&each)
        )
    }

    /// The users who arrived in the window and the churned per release of
    /// arrival, with the totals over every release.
    fn arrivals(&self) -> String {
        let each = format!(
            "SELECT distinct_id, first_value(release ORDER BY timestamp) \
               FILTER (WHERE release IS NOT NULL) AS rel, \
             substr(CAST(min(timestamp) AS VARCHAR), 1, 10) AS seen, \
             max(CASE WHEN {INTERACTION} THEN date END) AS ld \
             FROM {src} WHERE {w} AND {FOLLOWED} GROUP BY distinct_id",
            src = self.src,
            w = self.w,
        );
        format!(
            "SELECT rel, n, gone, sum(n) OVER () AS all_n, sum(gone) OVER () AS all_gone FROM \
             (SELECT rel, count(*) AS n, sum(gone) AS gone FROM ({}) r \
              WHERE rel IS NOT NULL AND ld IS NOT NULL AND fd IS NOT NULL GROUP BY rel) s \
             ORDER BY n DESC, rel LIMIT {RELEASES}",
            self.gone(&self.dated(&each))
        )
    }

    /// One row per user: when their last interaction was (`last_ts`), where
    /// (`place`) and in which session (`sid`), with `cancelled` and `gone`.
    fn last_seen(&self) -> String {
        self.gone(&format!(
            "WITH l AS (SELECT distinct_id, max(timestamp) AS t FROM {src} \
               WHERE {w} AND {FOLLOWED} AND {INTERACTION} GROUP BY distinct_id) \
             SELECT e.distinct_id, max(l.t) AS last_ts, \
                    substr(CAST(max(l.t) AS VARCHAR), 1, 10) AS ld, \
                    coalesce(max(coalesce(e.feature, e.path)), '(none)') AS place, \
                    max(e.session_id) AS sid \
             FROM l JOIN (SELECT distinct_id, timestamp, feature, path, session_id \
                          FROM {src} WHERE {w}) e \
             ON e.distinct_id = l.distinct_id AND e.timestamp = l.t \
             GROUP BY e.distinct_id",
            src = self.src,
            w = self.w,
        ))
    }

    /// Per last place, those who left (`c`) and those who stayed (`k`),
    /// with the totals over every place.
    fn places(&self) -> String {
        format!(
            "SELECT place, c, k, sum(c) OVER () AS all_c, sum(k) OVER () AS all_k FROM \
             (SELECT place, sum(gone) AS c, sum(1 - gone) AS k FROM ({}) p GROUP BY place) s \
             ORDER BY c DESC, place LIMIT {PLACES}",
            self.last_seen()
        )
    }
}

/// The sessions in which the churned users of [`churn`] were last active at
/// `place` (a feature or a page, as [`ChurnReport::last_place`] names it),
/// newest first, with the time of their last interaction: what to watch to
/// see why they left.
pub async fn churned_sessions(
    q: &QueryEngine,
    project: &str,
    map: Option<&FeatureMap>,
    f: &Filters,
    place: &str,
) -> Result<Vec<(String, String)>> {
    let mut params = f.params()?;
    let place = crate::bind(&mut params, place)?;
    let sql = format!(
        "SELECT sid, CAST(last_ts AS VARCHAR) AS ts FROM ({}) p \
         WHERE gone = 1 AND place = {place} AND sid IS NOT NULL \
         ORDER BY last_ts DESC LIMIT 200",
        Scope::of(map, f, Utc::now())?.last_seen()
    );
    let found = q.with_params(&params).sql(project, &sql).await?;
    let session = |r: &Map<String, Value>| Some((text(r, "sid")?, text(r, "ts")?));
    Ok(found.rows.iter().filter_map(session).collect())
}

/// The part of the report about what people did before they left, for the
/// days that are over at `now`: only its fields are filled ([`with`]).
///
/// One query after the other: each may hold a row per person, and together
/// they took the most memory of any page.
pub(super) async fn reasons(
    q: &QueryEngine,
    project: &str,
    map: Option<&FeatureMap>,
    f: &Filters,
    now: DateTime<Utc>,
) -> Result<ChurnReport> {
    let eligible = light::people(
        q,
        project,
        map,
        f,
        (now, At::midnight(now)),
        Quiet::default(),
    )
    .await?
    .eligible();
    let q = &q.with_params(&f.params()?);
    let s = Scope::of(map, f, now)?;
    let run = |sql: String| async move { q.sql(project, &sql).await };
    let back = run(s.back()).await?;
    let early = run(s.early()).await?;
    let friction = run(s.friction()).await?;
    let arrivals = run(s.arrivals()).await?;
    let places = run(s.places()).await?;
    let mut out = ChurnReport {
        counted_to: Some(s.today.to_string()),
        ..ChurnReport::default()
    };
    // Returns after a gap longer than the window → win-back.
    for r in &back.rows {
        let n = int(r, "n");
        match (text(r, "rel"), text(r, "feat")) {
            (Some(rel), _) => out.winback.by_release.push((rel, n)),
            (_, Some(feat)) => out.winback.by_feature.push((feat, n)),
            _ => {
                out.winback.users = n;
                out.winback.mean_active_days = int(r, "days") as f64 / n.max(1) as f64;
            }
        }
    }
    // Why: early adoption, friction, arrival release, last place.
    let adopters: Vec<(String, i64, i64)> = early
        .rows
        .iter()
        .filter_map(|r| Some((text(r, "feature")?, int(r, "adopters"), int(r, "gone"))))
        .collect();
    out.lift = lift(&adopters, eligible);
    let friction = friction.rows;
    let side = |gone: i64| friction.iter().find(|r| int(r, "gone") == gone);
    let mut met = (0, 0);
    if let (Some(left), Some(stayed)) = (side(1), side(0)) {
        met = (int(left, "n"), int(stayed, "n"));
        for (kind, k) in [
            ("Rage clicks", "rage"),
            ("Failed requests", "failed"),
            ("Slow pages (poor Web Vitals)", "slow"),
            (INTERRUPTED_KIND, "interrupted"),
        ] {
            out.friction.push((
                kind.to_owned(),
                int(left, k) as f64 / met.0.max(1) as f64,
                int(stayed, k) as f64 / met.1.max(1) as f64,
            ));
        }
    }
    let arrivals = arrivals.rows;
    let arrived = arrivals
        .first()
        .map_or((0, 0), |r| (int(r, "all_n"), int(r, "all_gone")));
    out.by_release = arrivals
        .iter()
        .filter_map(|r| {
            let n = int(r, "n");
            Some((text(r, "rel")?, n, int(r, "gone") as f64 / n.max(1) as f64))
        })
        .collect();
    let places = places.rows;
    let total = |k: &str| places.first().map_or(0, |r| int(r, k));
    let (left, stayed) = (total("all_c"), total("all_k"));
    let share = |n: i64, of: i64| n as f64 / of.max(1) as f64;
    out.last_place = places
        .iter()
        .filter(|r| int(r, "c") > 0)
        .filter_map(|r| {
            let (c, k) = (int(r, "c"), int(r, "k"));
            Some((text(r, "place")?, c, share(c, left), share(k, stayed)))
        })
        .collect();
    let errors = |gone: i64| side(gone).map_or(0, |r| int(r, "errors"));
    out.errors_at_end = (share(errors(1), left), share(errors(0), stayed));
    if left > 0 && stayed > 0 {
        let (c, k) = out.errors_at_end;
        out.friction.insert(0, ("Errors".to_owned(), c, k));
    }
    let mut all = comparisons(&out, met, (left, stayed), arrived);
    out.compared = all.len();
    all.truncate(MAX_COMPARISONS);
    out.comparisons = all;
    Ok(out)
}

/// The report of now, `light`, with the part that [`reasons`] made.
pub(super) fn with(light: ChurnReport, reasons: &ChurnReport) -> ChurnReport {
    let r = reasons.clone();
    ChurnReport {
        counted_to: r.counted_to,
        last_place: r.last_place,
        errors_at_end: r.errors_at_end,
        lift: r.lift,
        friction: r.friction,
        by_release: r.by_release,
        comparisons: r.comparisons,
        compared: r.compared,
        winback: r.winback,
        ..light
    }
}

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used)]
    use super::*;
    use crate::churn::churn;
    use crate::whole::tests::{engine, event};

    /// The report counts everyone, however few rows a read returns: 30
    /// people here, 20 rows (#1184).
    #[tokio::test]
    async fn everyone_counts_past_the_row_limit() {
        let mut all = Vec::new();
        let mut on = |u: i64, ago: i64, name: &str| {
            let mut e = event(&format!("u{u:02}"), &format!("s{u}-{ago}-{name}"), name);
            e.timestamp -= Duration::days(ago);
            e.role = Some(if u < 15 { "admin" } else { "viewer" }.into());
            e.release = Some(if u % 2 == 0 { "v1" } else { "v2" }.into());
            if name == "$pageview" {
                e.path = Some(if ago == 40 { "/bye" } else { "/home" }.into());
            }
            if name == "share" {
                e.feature = Some("share".into());
            }
            all.push(e);
        };
        for u in 0..30 {
            // All arrive 60 days ago; ten never come back after day 40.
            on(u, 60, "$pageview");
            on(u, 40, "$pageview");
            if u < 10 {
                on(u, 40, "$error");
                continue;
            }
            // Those who stay shared early, then came back after a month.
            on(u, 59, "share");
            if u % 2 == 0 {
                on(u, 30, "$pageview");
            }
            on(u, 5, "$pageview");
            on(u, 4, "$pageview");
        }
        // The first to stay is quiet, then cancels.
        on(10, 3, "bye");
        let map = openlens_featuremap::parse(
            "churn_event: bye\nfeatures:\n  - key: share\n    name: Share\n    entry: { routes: ['/share'] }\n",
        )
        .map
        .unwrap();
        let f = Filters::default();
        let read = async |max_rows: usize| {
            let (_dir, q) = engine(&all, max_rows);
            churn(&q, "p", Some(&map), &f, Quiet::default())
                .await
                .unwrap()
        };
        let r = read(20).await;
        assert_eq!((r.users, r.cancelled, r.quiet_matched), (30, 1, 19));
        assert_eq!(r.leave_week.iter().map(|w| w.1).sum::<i64>(), 11);
        assert_eq!(r.by_role.iter().map(|x| x.1).sum::<i64>(), 30);
        assert_eq!(r.by_release.iter().map(|x| x.1).sum::<i64>(), 30);
        assert_eq!(r.last_place[0].0, "/bye");
        assert_eq!(r.last_place[0].1, 10);
        // Each of them has a session to watch, an error right after or not.
        let (_dir, q) = engine(&all, 20);
        for (place, left, ..) in &r.last_place {
            let of = churned_sessions(&q, "p", Some(&map), &f, place);
            assert_eq!(of.await.unwrap().len() as i64, *left, "{place}");
        }
        assert!(r.errors_at_end.0 > 0.9 && r.errors_at_end.1 == 0.0, "{r:?}");
        let share = &r.lift[0];
        assert_eq!((share.adopters, share.non_adopters), (20, 10));
        assert!(share.churn_adopters < 0.1 && share.churn_non > 0.9);
        // Back after more than 14 days, active two days since or three.
        assert_eq!(r.winback.users, 20);
        assert_eq!(r.winback.by_release.iter().map(|x| x.1).sum::<i64>(), 20);
        assert!(r.winback.mean_active_days >= 2.0, "{:?}", r.winback);
        // Nothing depends on the rows one read returns.
        let every = read(10_000).await;
        let json = |r: &ChurnReport| serde_json::to_string(r).unwrap();
        assert_eq!(json(&r), json(&every));
    }

    /// The caller's limits, both when both are given; none lists everyone
    /// who has not churned.
    #[tokio::test]
    async fn quiet_users_are_those_the_caller_asks_for() {
        let mut all = Vec::new();
        // (user, days ago): steady; as active as before; quiet since.
        for (u, days) in [
            ("falling", vec![9, 16, 17, 18]),
            ("recent", vec![3, 16, 17, 18]),
            ("steady", vec![9, 10, 16]),
            ("gone", vec![30, 31]),
        ] {
            for ago in days {
                let mut e = event(u, &format!("s{ago}"), "$pageview");
                e.timestamp -= Duration::days(ago);
                all.push(e);
            }
        }
        let (_dir, q) = engine(&all, 100);
        let of = async |idle_days, min_drop| {
            let quiet = Quiet {
                idle_days,
                min_drop,
            };
            let f = Filters::default();
            let r = churn(&q, "p", None, &f, quiet).await.unwrap();
            assert_eq!(r.quiet_matched, r.quiet.len() as i64);
            r.quiet
                .into_iter()
                .map(|u| u.distinct_id)
                .collect::<Vec<String>>()
        };
        assert_eq!(of(None, None).await, ["falling", "steady", "recent"]);
        assert_eq!(of(Some(8), None).await, ["falling", "steady"]);
        assert_eq!(of(None, Some(1)).await, ["falling", "recent"]);
        assert_eq!(of(Some(8), Some(1)).await, ["falling"]);
    }
}
