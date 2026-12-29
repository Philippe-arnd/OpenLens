//! The churn report, every count of people made in SQL (#1184): the rows
//! read follow the days, features, releases and roles, not the people, so
//! no report is made on the part of them one read returns.

use std::collections::HashMap;

use chrono::{Datelike, Utc};
use openlens_featuremap::FeatureMap;
use openlens_query::QueryEngine;

use super::*;
use crate::errors::INTERRUPTED;
use crate::population::FOLLOWED;
use crate::whole::ASK;
use crate::{Filters, Result, int, source};

/// Roles, releases and places listed at most, each the most users first.
const ROLES: usize = 12;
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
    away: i64,
    wherever: String,
    kept: &'static str,
}

impl Scope {
    fn of(map: Option<&FeatureMap>, f: &Filters) -> Result<Self> {
        let c = map.map_or(14, |m| i64::from(m.churn_days()));
        let away = crate::tasks::days_for_returns(c);
        Ok(Self {
            src: source(map),
            w: f.clause(90)?,
            today: Utc::now().date_naive(),
            c,
            cancel: map
                .and_then(|m| m.churn_event.as_deref())
                .map(|ev| crate::lit(ev).map(|ev| format!("event = {ev}")))
                .transpose()?,
            away,
            wherever: crate::tasks::wherever(f).clause(away)?,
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

    /// One row per user: `role`, `seen` and `ld` (first and last active
    /// days in the window), `recent` and `before`.
    fn active(&self) -> String {
        format!(
            "SELECT distinct_id, role, substr(first, 1, 10) AS seen, substr(last, 1, 10) AS ld, \
             recent, before FROM ({}) u",
            users_sql(&self.src, &self.w, FOLLOWED, self.c)
        )
    }

    /// [`Self::active`] with `fd`, `cancelled` and `gone`.
    fn users(&self) -> String {
        self.gone(&self.dated(&self.active()))
    }

    /// The users per day of their first visit and last active day (without
    /// `rk`: 90 days at most, and none, so 8,372 rows), then per role, the
    /// most users first, and lifetime. `at_start`: those of them active in
    /// the window before the last one, who are counted at the start of it.
    fn lives(&self) -> String {
        format!(
            "SELECT *, sum(n) OVER (PARTITION BY rk) AS size FROM \
             (SELECT rk, fd, ld, cancelled, life, gone, count(*) AS n, \
              sum(CASE WHEN seen < '{start}' AND ld >= '{back}' THEN 1 ELSE 0 END) AS at_start FROM \
              (SELECT p.*, '=' || coalesce(role, '(none)') AS rk, \
               CAST(ld AS DATE) - CAST(fd AS DATE) AS life FROM ({users}) p) q \
              GROUP BY GROUPING SETS ((fd, ld, cancelled, life, gone), (rk, life, gone))) g \
             ORDER BY rk IS NOT NULL, size DESC, rk LIMIT {ASK}",
            users = self.users(),
            start = self.ago(self.c),
            back = self.ago(2 * self.c),
        )
    }

    /// The users who have not churned and pass `quiet`, the longest
    /// without activity first; `matched` counts them all.
    fn quiet(&self, quiet: Quiet) -> String {
        format!(
            "SELECT distinct_id, role, ld, recent, before, count(*) OVER () AS matched \
             FROM ({users}) p WHERE gone = 0{passes} ORDER BY ld, distinct_id LIMIT {MAX_QUIET}",
            users = self.gone(&self.active()),
            passes = quiet.sql(self.today),
        )
    }

    /// The days between two active days of a user, and how often.
    fn gaps(&self) -> String {
        format!(
            "SELECT gap, count(*) AS n FROM \
             (SELECT CAST(date AS DATE) - CAST(lag(date) OVER \
              (PARTITION BY distinct_id ORDER BY date) AS DATE) AS gap FROM \
              (SELECT distinct_id, date FROM {src} \
               WHERE {w} AND {FOLLOWED} AND {INTERACTION} GROUP BY distinct_id, date) d) g \
             WHERE gap IS NOT NULL GROUP BY gap ORDER BY gap",
            src = self.src,
            w = self.w,
        )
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
                      OR (prev IS NULL AND p.first_seen < now() - INTERVAL '{away} days')) \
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

/// `n` users who lived `life` days, for [`survival`].
fn alike(life: i64, gone: bool, n: i64) -> impl Iterator<Item = (i64, bool)> {
    std::iter::repeat_n((life, gone), usize::try_from(n).unwrap_or(0))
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
        Scope::of(map, f)?.last_seen()
    );
    let found = q.with_params(&params).sql(project, &sql).await?;
    let session = |r: &Map<String, Value>| Some((text(r, "sid")?, text(r, "ts")?));
    Ok(found.rows.iter().filter_map(session).collect())
}

/// The churn report of a project.
pub async fn churn(
    q: &QueryEngine,
    project: &str,
    map: Option<&FeatureMap>,
    f: &Filters,
    quiet: Quiet,
) -> Result<ChurnReport> {
    let q = &q.with_params(&f.params()?);
    let s = Scope::of(map, f)?;
    let (c, today) = (s.c, s.today);
    let active_rows = crate::tasks::event_rows(&s.src, f, c)?;
    let run = |sql: String| async move { q.sql(project, &sql).await };
    let (lives, listed, gaps, back, resurrected) = futures::join!(
        run(s.lives()),
        run(s.quiet(quiet)),
        run(s.gaps()),
        run(s.back()),
        crate::tasks::resurrected(q, project, &active_rows, f, c),
    );
    let (early, friction, arrivals, places) = futures::join!(
        run(s.early()),
        run(s.friction()),
        run(s.arrivals()),
        run(s.places()),
    );
    let mut out = ChurnReport {
        window: c,
        resurrected: resurrected.unwrap_or(0),
        quiet_filter: quiet,
        ..ChurnReport::default()
    };
    // How many leave, when, and after how long.
    let eligible = lifetimes(&mut out, &lives?.rows, today);
    let listed = listed?.rows;
    out.quiet_matched = listed.first().map_or(0, |r| int(r, "matched"));
    out.quiet = listed
        .iter()
        .filter_map(|r| {
            let last_day = text(r, "ld")?;
            Some(QuietUser {
                distinct_id: text(r, "distinct_id")?,
                role: text(r, "role"),
                idle_days: (today - day(&last_day)?).num_days(),
                last_day,
                recent_days: int(r, "recent"),
                before_days: int(r, "before"),
            })
        })
        .collect();
    // Gaps between active days → a suggested window.
    let gaps: Vec<(i64, i64)> = gaps?
        .rows
        .iter()
        .map(|r| (int(r, "gap"), int(r, "n")))
        .collect();
    out.suggested_from = gaps.iter().map(|g| g.1).sum();
    out.suggested = p90(&gaps).map(|p90| {
        [7, 14, 21, 30, 45, 60]
            .into_iter()
            .find(|&s| s >= p90)
            .unwrap_or(60)
    });
    // Returns after a gap longer than the window → win-back.
    for r in &back?.rows {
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
    let adopters: Vec<(String, i64, i64)> = early?
        .rows
        .iter()
        .filter_map(|r| Some((text(r, "feature")?, int(r, "adopters"), int(r, "gone"))))
        .collect();
    out.lift = lift(&adopters, eligible);
    let friction = friction?.rows;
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
    let arrivals = arrivals?.rows;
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
    let places = places?.rows;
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

/// Fill the counts, the weeks, the survival and the roles from the rows of
/// [`Scope::lives`]; returns the users who arrived in the window
/// [`EARLY_DAYS`] ago or more, and of them the churned.
fn lifetimes(out: &mut ChurnReport, rows: &[Map<String, Value>], today: NaiveDate) -> (i64, i64) {
    let start = today - Duration::days(out.window);
    let old = today - Duration::days(EARLY_DAYS);
    let mut eligible = (0, 0);
    let mut lives: Vec<(i64, bool)> = Vec::new();
    let mut roles: HashMap<String, Vec<(i64, bool)>> = HashMap::new();
    let mut weeks: HashMap<String, i64> = HashMap::new();
    let mut leave: HashMap<i64, i64> = HashMap::new();
    for r in rows {
        let (n, gone) = (int(r, "n"), int(r, "gone") > 0);
        // None for those who were there before the window.
        let life = r.get("life").and_then(Value::as_i64);
        if let Some(role) = text(r, "rk") {
            let role = role.strip_prefix('=').unwrap_or(&role).to_owned();
            if let Some(life) = life {
                roles.entry(role).or_default().extend(alike(life, gone, n));
            }
            continue;
        }
        let date = |k: &str| text(r, k).as_deref().and_then(day);
        let Some(last) = date("ld") else {
            continue;
        };
        out.users += n;
        out.cancelled += n * int(r, "cancelled");
        let at_start = int(r, "at_start");
        out.active_at_start += at_start;
        if gone {
            out.churned_recent += at_start;
            let monday = last - Duration::days(i64::from(last.weekday().num_days_from_monday()));
            *weeks
                .entry(monday.format("%Y-%m-%d").to_string())
                .or_default() += n;
        }
        let (Some(first), Some(life)) = (date("fd"), life) else {
            continue;
        };
        out.arrived += n;
        lives.extend(alike(life, gone, n));
        if first >= start {
            out.new_recent += n;
        }
        if first <= old {
            eligible.0 += n;
            eligible.1 += if gone { n } else { 0 };
        }
        if gone {
            *leave.entry((life / 7).min(12)).or_default() += n;
        }
    }
    out.by_week = weeks.into_iter().collect();
    out.by_week.sort();
    out.leave_week = leave.into_iter().collect();
    out.leave_week.sort_unstable();
    out.survival = survival(&lives, &SURVIVAL_AT);
    out.median_days = median_days(&lives);
    out.by_role = roles
        .into_iter()
        .map(|(k, v)| {
            let s30 = survival(&v, &[30]).first().map_or(1.0, |x| x.1);
            (k, v.len() as i64, s30)
        })
        .collect();
    out.by_role
        .sort_by(|a, b| b.1.cmp(&a.1).then(a.0.cmp(&b.0)));
    out.by_role.truncate(ROLES);
    eligible
}

/// The 90th percentile of `(value, how many)`, values ascending.
fn p90(counts: &[(i64, i64)]) -> Option<i64> {
    let n: i64 = counts.iter().map(|c| c.1).sum();
    let mut before = (n - 1) * 9 / 10;
    counts.iter().find_map(|(v, k)| {
        before -= k;
        (before < 0).then_some(*v)
    })
}

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used)]
    use super::*;
    use crate::whole::tests::{engine, event};

    #[test]
    fn the_percentile_counts_every_value() {
        // 1 nine times, then 5: the ninth of ten is still 1.
        assert_eq!(p90(&[(1, 9), (5, 1)]), Some(1));
        assert_eq!(p90(&[(1, 8), (5, 2)]), Some(5));
        assert_eq!(p90(&[]), None);
    }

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
