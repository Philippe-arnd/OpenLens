//! Churn as one section (#247), around the PM's questions: how many am I
//! losing, after how long, at which moment, with what friction, and who is
//! quiet now. A user has churned after `churn_after_days` without an
//! event (docs/kpis.md), or at once when they send the map's
//! `churn_event` (an explicit cancel, #269). Last 90 days, identified users.
//!
//! Part 2 (#269): why they leave (features adopted early by those who
//! stay, friction on the last day, the release they arrived on, survival
//! by role), and what brought back the users who returned.
//!
//! No rule says who is at risk nor why people leave (D-217): the caller
//! filters the quiet users by idle time and drop, and `comparisons` gives
//! what differs between those who left and those who stayed, each with
//! both sizes, the difference and its interval.

use std::collections::{HashMap, HashSet};

use chrono::{NaiveDate, Utc};
use openlens_featuremap::FeatureMap;
use openlens_query::QueryEngine;
use serde::{Deserialize, Serialize};
use serde_json::{Map, Value};

use crate::candidates::{self, Candidate};
use crate::{Filters, INTERACTION, Result, USER, int, source, text};

mod line;
pub(crate) use line::{Reads, line};

/// Quiet users listed at most.
pub const MAX_QUIET: usize = 100;
/// Comparisons listed at most.
pub const MAX_COMPARISONS: usize = 20;

/// Which users who have not churned to list: those that pass every limit
/// given.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Quiet {
    /// Without activity for this many days or more.
    #[serde(default)]
    pub idle_days: Option<i64>,
    /// Active on fewer days in the last window than in the one before, by
    /// this many days or more.
    #[serde(default)]
    pub min_drop: Option<i64>,
}

impl Quiet {
    /// Refuse a limit nothing can meet.
    ///
    /// # Errors
    /// What to fix, in words.
    pub fn check(&self) -> std::result::Result<(), String> {
        for (name, v) in [("idle_days", self.idle_days), ("min_drop", self.min_drop)] {
            if v.is_some_and(|d| !(0..=90).contains(&d)) {
                return Err(format!("{name} must be between 0 and 90 days"));
            }
        }
        Ok(())
    }

    /// A user idle for `idle` days, active on `recent` days of the last
    /// window and `before` of the one before, passes.
    #[must_use]
    pub fn keeps(&self, idle: i64, recent: i64, before: i64) -> bool {
        self.idle_days.is_none_or(|d| idle >= d)
            && self.min_drop.is_none_or(|d| before - recent >= d)
    }
}

/// A user who has not churned, with how long they have been quiet and how
/// their activity moved.
#[derive(Debug, Clone, Serialize)]
pub struct QuietUser {
    /// User id.
    pub distinct_id: String,
    /// Raw role, if any.
    pub role: Option<String>,
    /// Last active day (YYYY-MM-DD).
    pub last_day: String,
    /// Days since then.
    pub idle_days: i64,
    /// Active days in the last window vs the one before.
    pub recent_days: i64,
    /// Active days in the window before.
    pub before_days: i64,
}

/// The churn section's numbers.
#[derive(Debug, Clone, Default, Serialize)]
pub struct ChurnReport {
    /// The churn window used (days).
    pub window: i64,
    /// A window suggested by the data (the 90th percentile of gaps between
    /// active days, rounded to 7, 14, 21, 30, 45 or 60).
    pub suggested: Option<i64>,
    /// The gaps between active days it rests on.
    pub suggested_from: i64,
    /// Users active at the start of the last window.
    pub active_at_start: i64,
    /// Of them, churned since.
    pub churned_recent: i64,
    /// New users in the last window.
    pub new_recent: i64,
    /// Users who churned and came back in the last 30 days.
    pub resurrected: i64,
    /// (week start YYYY-MM-DD, users whose last active day fell that week
    /// and who have churned), oldest first.
    pub by_week: Vec<(String, i64)>,
    /// Survival: (days since first visit, share still active), Kaplan–Meier.
    pub survival: Vec<(i64, f64)>,
    /// Median lifetime in days, when the curve crosses one half.
    pub median_days: Option<i64>,
    /// Churned users by week of life at departure (0 = first week).
    pub leave_week: Vec<(i64, i64)>,
    /// Last place before leaving: (feature or page, churned users, share
    /// of churned users, share of retained users' last place).
    pub last_place: Vec<(String, i64, f64, f64)>,
    /// Share of churned users with an error in their last active day, and
    /// the same for retained users.
    pub errors_at_end: (f64, f64),
    /// The users who have not churned and pass `quiet_filter`, the longest
    /// without activity first, at most [`MAX_QUIET`].
    pub quiet: Vec<QuietUser>,
    /// How many pass it, listed or not.
    pub quiet_matched: i64,
    /// The limits the caller gave.
    pub quiet_filter: Quiet,
    /// Users counted.
    pub users: i64,
    /// Features adopted in the first 14 days of life, with the churn of
    /// adopters and non-adopters (correlation, not cause), most adopters first.
    pub lift: Vec<Lift>,
    /// Friction on the last active day: (kind, share of churned users,
    /// share of retained users). Failed requests leave out those the
    /// visitor interrupted, given apart as [`INTERRUPTED_KIND`] (#971).
    pub friction: Vec<(String, f64, f64)>,
    /// Churn by the release users arrived on: (release, users, churned share).
    pub by_release: Vec<(String, i64, f64)>,
    /// Survival by role: (role, users, share still active 30 days after
    /// their first visit).
    pub by_role: Vec<(String, i64, f64)>,
    /// Users who sent the map's `churn_event` (counted as churned).
    pub cancelled: i64,
    /// What differs between the users who left and those who stayed: the
    /// features tried early, the friction of the last day, the last place,
    /// the release of arrival. The least likely by chance first, at most
    /// [`MAX_COMPARISONS`]. Correlations, never causes.
    pub comparisons: Vec<Candidate>,
    /// How many were compared, listed or not: the more comparisons, the
    /// more of them look large by chance.
    pub compared: usize,
    /// Users who came back after churning, last 30 days.
    pub winback: WinBack,
}

/// One feature's link with staying (#269).
#[derive(Debug, Clone, Default, Serialize, PartialEq)]
pub struct Lift {
    /// Feature key.
    pub feature: String,
    /// Users who used it in their first 14 days.
    pub adopters: i64,
    /// Users who did not.
    pub non_adopters: i64,
    /// Churned share of adopters.
    pub churn_adopters: f64,
    /// Churned share of non-adopters.
    pub churn_non: f64,
}

/// What brought churned users back (#269).
#[derive(Debug, Clone, Default, Serialize)]
pub struct WinBack {
    /// Users back in the last 30 days after a gap longer than the window.
    pub users: i64,
    /// (release on the day they returned, users).
    pub by_release: Vec<(String, i64)>,
    /// (first feature used on the day they returned, users).
    pub by_feature: Vec<(String, i64)>,
    /// Mean active days since they returned.
    pub mean_active_days: f64,
}

/// Days of life in which adoption is measured.
const EARLY_DAYS: i64 = 14;
/// The friction of requests the visitor interrupted (#971): the page was
/// hidden during the request, or it was aborted. Shown apart from failed
/// requests, and not compared.
pub const INTERRUPTED_KIND: &str = "Requests interrupted by the visitor";

/// Per feature, the churn of its early adopters and of the others (pure).
/// `first`: user → first day; `gone`: user → churned; `adopted`: (user,
/// feature, first use day). Only users first seen 14 days ago or more.
#[must_use]
pub fn lift(
    first: &HashMap<String, NaiveDate>,
    gone: &HashMap<String, bool>,
    adopted: &[(String, String, NaiveDate)],
    today: NaiveDate,
) -> Vec<Lift> {
    let eligible: Vec<&String> = first
        .iter()
        .filter(|(_, d)| (today - **d).num_days() >= EARLY_DAYS)
        .map(|(u, _)| u)
        .collect();
    let mut early: HashMap<&str, std::collections::HashSet<&str>> = HashMap::new();
    for (u, f, d) in adopted {
        if let Some(f0) = first.get(u)
            && (*d - *f0).num_days() < EARLY_DAYS
        {
            early.entry(f.as_str()).or_default().insert(u.as_str());
        }
    }
    let mut out: Vec<Lift> = early
        .into_iter()
        .filter_map(|(feat, users)| {
            let (mut a, mut ac, mut n, mut nc) = (0i64, 0i64, 0i64, 0i64);
            for u in &eligible {
                let g = gone.get(*u).copied().unwrap_or(false);
                if users.contains(u.as_str()) {
                    a += 1;
                    ac += i64::from(g);
                } else {
                    n += 1;
                    nc += i64::from(g);
                }
            }
            (a > 0 && n > 0).then(|| Lift {
                feature: feat.to_owned(),
                adopters: a,
                non_adopters: n,
                churn_adopters: ac as f64 / a as f64,
                churn_non: nc as f64 / n as f64,
            })
        })
        .collect();
    out.sort_by(|x, y| {
        y.adopters
            .cmp(&x.adopters)
            .then((y.churn_non - y.churn_adopters).total_cmp(&(x.churn_non - x.churn_adopters)))
            .then(x.feature.cmp(&y.feature))
    });
    out.truncate(10);
    out
}

/// What differs between the users who left and those who stayed, from the
/// report's parts, the least likely by chance first (pure). `friction`:
/// churned and retained users whose last day was read; `places`: the same
/// for the last place; `arrived`: users with a release of arrival and,
/// of them, those who churned.
fn comparisons(
    r: &ChurnReport,
    friction: (i64, i64),
    places: (i64, i64),
    arrived: (i64, i64),
) -> Vec<Candidate> {
    let of = |share: f64, n: i64| (share * n as f64).round() as i64;
    let mut out = Vec::new();
    for l in &r.lift {
        out.extend(Candidate::shares(
            "feature",
            l.feature.as_str(),
            "Churned",
            (
                "did not use it in their first 14 days",
                of(l.churn_non, l.non_adopters),
                l.non_adopters,
            ),
            (
                "used it in their first 14 days",
                of(l.churn_adopters, l.adopters),
                l.adopters,
            ),
        ));
    }
    for (kind, c, k) in &r.friction {
        // Shown apart, never compared: the visitor stopped those requests.
        if kind == INTERRUPTED_KIND {
            continue;
        }
        let (nc, nk) = if kind == "Errors" { places } else { friction };
        out.extend(Candidate::shares(
            "friction",
            kind.as_str(),
            "Met it on their last active day",
            ("churned", of(*c, nc), nc),
            ("stayed", of(*k, nk), nk),
        ));
    }
    for (place, n, _, base) in &r.last_place {
        out.extend(Candidate::shares(
            "place",
            place.as_str(),
            "Last seen there",
            ("churned", *n, places.0),
            ("stayed", of(*base, places.1), places.1),
        ));
    }
    for (rel, n, share) in &r.by_release {
        let gone = of(*share, *n);
        out.extend(Candidate::shares(
            "release",
            rel.as_str(),
            "Churned",
            ("arrived on it", gone, *n),
            ("arrived on another", arrived.1 - gone, arrived.0 - n),
        ));
    }
    candidates::sort_by_p(&mut out);
    out
}

fn day(s: &str) -> Option<NaiveDate> {
    NaiveDate::parse_from_str(s.get(..10)?, "%Y-%m-%d").ok()
}

/// Kaplan–Meier survival from (lifetime in days, churned?) pairs, at the
/// given days.
#[must_use]
pub fn survival(lives: &[(i64, bool)], at: &[i64]) -> Vec<(i64, f64)> {
    let mut times: Vec<i64> = lives.iter().filter(|l| l.1).map(|l| l.0).collect();
    times.sort_unstable();
    times.dedup();
    let mut s = 1.0;
    let mut curve: Vec<(i64, f64)> = vec![(0, 1.0)];
    for t in times {
        let at_risk = lives.iter().filter(|l| l.0 >= t).count() as f64;
        let died = lives.iter().filter(|l| l.1 && l.0 == t).count() as f64;
        if at_risk > 0.0 {
            s *= 1.0 - died / at_risk;
        }
        curve.push((t, s));
    }
    at.iter()
        .map(|&d| {
            let v = curve
                .iter()
                .rev()
                .find(|(t, _)| *t <= d)
                .map_or(1.0, |c| c.1);
            (d, v)
        })
        .collect()
}

/// The churn numbers of the board's Retention tile (#616): the churn
/// rate and the median lifetime, read with the same users query and the
/// same rules as [`churn`], so the board and the Churn page agree.
#[derive(Debug, Clone, Default, Serialize)]
pub struct ChurnLine {
    /// The churn window used (days).
    pub window: i64,
    /// Users active at the start of the last window.
    pub active_at_start: i64,
    /// Of them, churned since.
    pub churned_recent: i64,
    /// Median lifetime in days (Kaplan–Meier), when the curve crosses
    /// one half.
    pub median_days: Option<i64>,
    /// The churn rate, `churned_recent` over `active_at_start`.
    pub churn_rate: Option<f64>,
    /// Its 95% range (#1097, D-240).
    pub churn_rate_range: Option<crate::ranges::Range>,
}

impl ChurnLine {
    /// The churn rate (docs/kpis.md): churned ÷ active at the start; none
    /// when nobody was active at the start.
    #[must_use]
    pub fn rate(&self) -> Option<f64> {
        (self.active_at_start > 0)
            .then_some(self.churned_recent as f64 / self.active_at_start as f64)
    }
}

/// One row per person of `ident` (the condition on `distinct_id`: [`USER`],
/// or `true` for one known person) over the window `w`: `distinct_id`,
/// `role`, `first` and `last` (interactions only), and the active days in
/// the last churn window `c` (`recent`) and in the one before (`before`).
pub(crate) fn users_sql(src: &str, w: &str, ident: &str, c: i64) -> String {
    format!(
        "SELECT distinct_id, max(role) AS role, CAST(min(timestamp) AS VARCHAR) AS first, \
         CAST(max(timestamp) AS VARCHAR) AS last, \
         count(DISTINCT CASE WHEN timestamp >= now() - INTERVAL '{c} days' THEN date END) AS recent, \
         count(DISTINCT CASE WHEN timestamp < now() - INTERVAL '{c} days' \
               AND timestamp >= now() - INTERVAL '{c2} days' THEN date END) AS before \
         FROM {src} WHERE {w} AND {ident} AND {INTERACTION} GROUP BY distinct_id",
        c2 = 2 * c
    )
}

/// The users who sent the map's `churn_event` over the window `w`.
async fn cancelled(
    q: &QueryEngine,
    project: &str,
    src: &str,
    w: &str,
    map: Option<&FeatureMap>,
) -> Result<HashSet<String>> {
    let Some(ev) = map.and_then(|m| m.churn_event.as_deref()) else {
        return Ok(HashSet::new());
    };
    let sql = format!(
        "SELECT DISTINCT distinct_id FROM {src} WHERE {w} AND event = {}",
        crate::lit(ev)?
    );
    Ok(q.sql(project, &sql)
        .await?
        .rows
        .iter()
        .filter_map(|r| text(r, "distinct_id"))
        .collect())
}

/// A user of [`users_sql`]: their first and last active days, the days
/// since, whether they cancelled, and whether they churned.
pub(crate) struct Life {
    pub id: String,
    pub first: NaiveDate,
    pub last: NaiveDate,
    pub idle: i64,
    pub explicit: bool,
    pub gone: bool,
}

/// The user of a [`users_sql`] row, `today`, with the churn window `c`.
pub(crate) fn life(
    r: &Map<String, Value>,
    today: NaiveDate,
    c: i64,
    cancelled: &HashSet<String>,
) -> Option<Life> {
    let (id, first, last) = (
        text(r, "distinct_id")?,
        text(r, "first").as_deref().and_then(day)?,
        text(r, "last").as_deref().and_then(day)?,
    );
    let idle = (today - last).num_days();
    let explicit = cancelled.contains(&id);
    Some(Life {
        id,
        first,
        last,
        idle,
        explicit,
        gone: idle > c || explicit,
    })
}

/// Active in the window before the last one, which starts at `start`:
/// counted at its start.
fn at_start(first: NaiveDate, last: NaiveDate, start: NaiveDate, c: i64) -> bool {
    first < start && last >= start - chrono::Duration::days(c)
}

/// The first day the Kaplan–Meier curve of `lives` falls under one half.
fn median_days(lives: &[(i64, bool)]) -> Option<i64> {
    let fine: Vec<i64> = (0..=90).collect();
    survival(lives, &fine)
        .into_iter()
        .find(|(_, s)| *s < 0.5)
        .map(|(d, _)| d)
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
    let src = source(map);
    let w = f.clause(90)?;
    let c = map.map_or(14, |m| i64::from(m.churn_days()));
    let users_sql = users_sql(&src, &w, USER, c);
    let days_sql = format!(
        "SELECT distinct_id, date, max(release) AS rel, min(feature) AS feat FROM {src} WHERE {w} AND {USER} AND {INTERACTION} \
         GROUP BY distinct_id, date ORDER BY distinct_id, date LIMIT 500000"
    );
    let adopt_sql = format!(
        "SELECT distinct_id, feature, CAST(min(timestamp) AS VARCHAR) AS t FROM {src} \
         WHERE {w} AND {USER} AND feature IS NOT NULL GROUP BY distinct_id, feature LIMIT 500000"
    );
    let friction_sql = format!(
        "WITH l AS (SELECT distinct_id, max(date) AS d FROM {src} WHERE {w} AND {USER} AND {INTERACTION} GROUP BY distinct_id) \
         SELECT e.distinct_id, \
                max(CASE WHEN e.event = '$click' AND e.click_rage THEN 1 ELSE 0 END) AS rage, \
                max(CASE WHEN e.event = '$request_failed' AND NOT e.intr THEN 1 ELSE 0 END) AS failed, \
                max(CASE WHEN e.event = '$vital' AND e.vital_rating = 'poor' THEN 1 ELSE 0 END) AS slow, \
                max(CASE WHEN e.event = '$request_failed' AND e.intr THEN 1 ELSE 0 END) AS interrupted \
         FROM (SELECT distinct_id, event, click_rage, vital_rating, {interrupted} AS intr, date FROM {src} WHERE {w}) e \
         JOIN l ON e.distinct_id = l.distinct_id AND e.date = l.d GROUP BY e.distinct_id",
        interrupted = crate::errors::INTERRUPTED
    );
    let release_sql = format!(
        "SELECT distinct_id, first_value(release ORDER BY timestamp) AS rel FROM {src} \
         WHERE {w} AND {USER} AND release IS NOT NULL GROUP BY distinct_id"
    );
    let active_rows = crate::tasks::event_rows(&src, f)?;
    let last_sql = format!(
        "WITH l AS (SELECT distinct_id, max(timestamp) AS t FROM {src} WHERE {w} AND {USER} AND {INTERACTION} GROUP BY distinct_id) \
         SELECT e.distinct_id, max(coalesce(e.feature, e.path)) AS place, \
                max(CASE WHEN ev.event = '$error' THEN 1 ELSE 0 END) AS err \
         FROM (SELECT distinct_id, timestamp, date, feature, path FROM {src} WHERE {w}) e \
         JOIN l ON e.distinct_id = l.distinct_id AND e.timestamp = l.t \
         LEFT JOIN (SELECT distinct_id, event, date FROM {src} WHERE {w} AND event = '$error') ev \
           ON ev.distinct_id = e.distinct_id AND ev.date = e.date \
         GROUP BY e.distinct_id"
    );
    let (u, d, l, resurrected) = futures::join!(
        q.sql(project, &users_sql),
        q.sql(project, &days_sql),
        q.sql(project, &last_sql),
        crate::tasks::resurrected(q, project, &active_rows, f, c),
    );
    let (adopt, fr, rel) = futures::join!(
        q.sql(project, &adopt_sql),
        q.sql(project, &friction_sql),
        q.sql(project, &release_sql),
    );
    let cancelled = cancelled(q, project, &src, &w, map).await?;
    let today = Utc::now().date_naive();
    let mut out = ChurnReport {
        window: c,
        resurrected: resurrected.unwrap_or(0),
        quiet_filter: quiet,
        ..ChurnReport::default()
    };
    let mut churned: HashMap<String, bool> = HashMap::new();
    let mut firsts: HashMap<String, NaiveDate> = HashMap::new();
    let mut roles: HashMap<String, Vec<(i64, bool)>> = HashMap::new();
    let mut lives: Vec<(i64, bool)> = Vec::new();
    let mut weeks: HashMap<String, i64> = HashMap::new();
    let mut leave: HashMap<i64, i64> = HashMap::new();
    let start = today - chrono::Duration::days(c);
    for r in &u?.rows {
        let Some(Life {
            id,
            first,
            last,
            idle,
            explicit,
            gone,
        }) = life(r, today, c, &cancelled)
        else {
            continue;
        };
        out.users += 1;
        out.cancelled += i64::from(explicit);
        churned.insert(id.clone(), gone);
        firsts.insert(id.clone(), first);
        let life = (last - first).num_days();
        lives.push((life, gone));
        roles
            .entry(text(r, "role").unwrap_or_else(|| "(none)".into()))
            .or_default()
            .push((life, gone));
        if first >= start {
            out.new_recent += 1;
        }
        if at_start(first, last, start, c) {
            out.active_at_start += 1;
            if gone {
                out.churned_recent += 1;
            }
        }
        if gone {
            let monday = last
                - chrono::Duration::days(i64::from(
                    chrono::Datelike::weekday(&last).num_days_from_monday(),
                ));
            *weeks
                .entry(monday.format("%Y-%m-%d").to_string())
                .or_default() += 1;
            *leave.entry((life / 7).min(12)).or_default() += 1;
        } else {
            let recent = int(r, "recent");
            let before = int(r, "before");
            if quiet.keeps(idle, recent, before) {
                out.quiet.push(QuietUser {
                    distinct_id: id,
                    role: text(r, "role"),
                    last_day: last.format("%Y-%m-%d").to_string(),
                    idle_days: idle,
                    recent_days: recent,
                    before_days: before,
                });
            }
        }
    }
    out.quiet_matched = out.quiet.len() as i64;
    out.quiet.sort_by(|a, b| {
        b.idle_days
            .cmp(&a.idle_days)
            .then(a.distinct_id.cmp(&b.distinct_id))
    });
    out.quiet.truncate(MAX_QUIET);
    let mut by_week: Vec<(String, i64)> = weeks.into_iter().collect();
    by_week.sort();
    out.by_week = by_week;
    let mut lw: Vec<(i64, i64)> = leave.into_iter().collect();
    lw.sort_unstable();
    out.leave_week = lw;
    let points: Vec<i64> = [0, 1, 2, 3, 7, 14, 21, 30, 45, 60, 75, 90].to_vec();
    out.survival = survival(&lives, &points);
    out.median_days = median_days(&lives);
    // Gaps between active days → a suggested window; returns after a gap
    // longer than the window in the last 30 days → win-back.
    let mut gaps: Vec<i64> = Vec::new();
    let mut prev: Option<(String, NaiveDate)> = None;
    let mut back: HashMap<String, (NaiveDate, Option<String>, Option<String>)> = HashMap::new();
    let mut active_after: HashMap<String, i64> = HashMap::new();
    let recent = today - chrono::Duration::days(30);
    for r in &d?.rows {
        let (Some(id), Some(dt)) = (
            text(r, "distinct_id"),
            text(r, "date").as_deref().and_then(day),
        ) else {
            continue;
        };
        if let Some((pid, pd)) = &prev
            && *pid == id
        {
            let gap = (dt - *pd).num_days();
            gaps.push(gap);
            if gap > c && dt >= recent {
                back.insert(id.clone(), (dt, text(r, "rel"), text(r, "feat")));
                active_after.insert(id.clone(), 0);
            }
        }
        if let Some(n) = active_after.get_mut(&id) {
            *n += 1;
        }
        prev = Some((id, dt));
    }
    out.winback.users = back.len() as i64;
    let mut wr: HashMap<String, i64> = HashMap::new();
    let mut wf: HashMap<String, i64> = HashMap::new();
    for (rel, feat) in back.values().map(|(_, r, f)| (r, f)) {
        *wr.entry(rel.clone().unwrap_or_else(|| "(none)".into()))
            .or_default() += 1;
        *wf.entry(feat.clone().unwrap_or_else(|| "(page)".into()))
            .or_default() += 1;
    }
    let top = |m: HashMap<String, i64>| {
        let mut v: Vec<(String, i64)> = m.into_iter().collect();
        v.sort_by(|a, b| b.1.cmp(&a.1).then(a.0.cmp(&b.0)));
        v.truncate(8);
        v
    };
    out.winback.by_release = top(wr);
    out.winback.by_feature = top(wf);
    out.winback.mean_active_days = if active_after.is_empty() {
        0.0
    } else {
        active_after.values().sum::<i64>() as f64 / active_after.len() as f64
    };
    // Why: early adoption, friction, arrival release, roles.
    let adopted: Vec<(String, String, NaiveDate)> = adopt?
        .rows
        .iter()
        .filter_map(|r| {
            Some((
                text(r, "distinct_id")?,
                text(r, "feature")?,
                text(r, "t").as_deref().and_then(day)?,
            ))
        })
        .collect();
    out.lift = lift(&firsts, &churned, &adopted, today);
    let mut fc = [0i64; 4];
    let mut fk = [0i64; 4];
    let (mut nc, mut nk) = (0i64, 0i64);
    for r in &fr?.rows {
        let Some(g) = text(r, "distinct_id").and_then(|id| churned.get(&id).copied()) else {
            continue;
        };
        let hits = [
            int(r, "rage"),
            int(r, "failed"),
            int(r, "slow"),
            int(r, "interrupted"),
        ];
        let (cnt, n) = if g {
            (&mut fc, &mut nc)
        } else {
            (&mut fk, &mut nk)
        };
        *n += 1;
        for (i, h) in hits.iter().enumerate() {
            cnt[i] += i64::from(*h > 0);
        }
    }
    if nc > 0 && nk > 0 {
        for (i, kind) in [
            "Rage clicks",
            "Failed requests",
            "Slow pages (poor Web Vitals)",
            INTERRUPTED_KIND,
        ]
        .iter()
        .enumerate()
        {
            out.friction.push((
                (*kind).to_owned(),
                fc[i] as f64 / nc as f64,
                fk[i] as f64 / nk as f64,
            ));
        }
    }
    let mut rels: HashMap<String, (i64, i64)> = HashMap::new();
    for r in &rel?.rows {
        if let (Some(id), Some(rl)) = (text(r, "distinct_id"), text(r, "rel"))
            && let Some(g) = churned.get(&id)
        {
            let e = rels.entry(rl).or_default();
            e.0 += 1;
            e.1 += i64::from(*g);
        }
    }
    let arrived = rels
        .values()
        .fold((0i64, 0i64), |(n, g), (x, y)| (n + x, g + y));
    let mut br: Vec<(String, i64, f64)> = rels
        .into_iter()
        .map(|(k, (n, g))| (k, n, g as f64 / n.max(1) as f64))
        .collect();
    br.sort_by(|a, b| b.1.cmp(&a.1).then(a.0.cmp(&b.0)));
    br.truncate(12);
    out.by_release = br;
    let mut rr: Vec<(String, i64, f64)> = roles
        .into_iter()
        .map(|(k, v)| {
            let s30 = survival(&v, &[30]).first().map_or(1.0, |x| x.1);
            (k, v.len() as i64, s30)
        })
        .collect();
    rr.sort_by(|a, b| b.1.cmp(&a.1).then(a.0.cmp(&b.0)));
    rr.truncate(12);
    out.by_role = rr;
    out.suggested_from = gaps.len() as i64;
    if !gaps.is_empty() {
        gaps.sort_unstable();
        let p90 = gaps[(gaps.len() - 1) * 9 / 10];
        out.suggested = [7, 14, 21, 30, 45, 60]
            .into_iter()
            .find(|&s| s >= p90)
            .or(Some(60));
    }
    // Last place and errors at the end, churned vs retained.
    let mut place_c: HashMap<String, i64> = HashMap::new();
    let mut place_r: HashMap<String, i64> = HashMap::new();
    let (mut n_c, mut n_r, mut err_c, mut err_r) = (0i64, 0i64, 0i64, 0i64);
    for r in &l?.rows {
        let Some(id) = text(r, "distinct_id") else {
            continue;
        };
        let Some(&gone) = churned.get(&id) else {
            continue;
        };
        let place = text(r, "place").unwrap_or_else(|| "(none)".into());
        let err = int(r, "err") > 0;
        if gone {
            n_c += 1;
            err_c += i64::from(err);
            *place_c.entry(place).or_default() += 1;
        } else {
            n_r += 1;
            err_r += i64::from(err);
            *place_r.entry(place).or_default() += 1;
        }
    }
    let mut lp: Vec<(String, i64, f64, f64)> = place_c
        .into_iter()
        .map(|(p, n)| {
            let base = place_r.get(&p).copied().unwrap_or(0) as f64 / n_r.max(1) as f64;
            (p, n, n as f64 / n_c.max(1) as f64, base)
        })
        .collect();
    lp.sort_by(|a, b| b.1.cmp(&a.1).then(a.0.cmp(&b.0)));
    lp.truncate(10);
    out.last_place = lp;
    out.errors_at_end = (
        err_c as f64 / n_c.max(1) as f64,
        err_r as f64 / n_r.max(1) as f64,
    );
    if n_c > 0 && n_r > 0 {
        out.friction.insert(
            0,
            (
                "Errors".to_owned(),
                out.errors_at_end.0,
                out.errors_at_end.1,
            ),
        );
    }
    let mut all = comparisons(&out, (nc, nk), (n_c, n_r), arrived);
    out.compared = all.len();
    all.truncate(MAX_COMPARISONS);
    out.comparisons = all;
    Ok(out)
}

#[cfg(test)]
mod tests {
    #![allow(clippy::expect_used)]
    use super::*;

    #[test]
    fn early_adopters_who_stay_rank_their_feature_first() {
        let today = NaiveDate::from_ymd_opt(2026, 11, 23).unwrap_or_default();
        let start = today - chrono::Duration::days(60);
        let mut first = HashMap::new();
        let mut gone = HashMap::new();
        let mut adopted = Vec::new();
        for i in 0..40 {
            let u = format!("u{i}");
            first.insert(u.clone(), start);
            // Half adopt `share` in week 1 and stay; the rest leave.
            let keeps = i < 20;
            gone.insert(u.clone(), !keeps);
            if keeps {
                adopted.push((
                    u.clone(),
                    "share".to_owned(),
                    start + chrono::Duration::days(3),
                ));
            }
            // Everyone uses `edit`, but late adoption does not count.
            adopted.push((
                u.clone(),
                "edit".to_owned(),
                start + chrono::Duration::days(if i % 2 == 0 { 2 } else { 30 }),
            ));
        }
        // A user too young to judge is left out.
        first.insert("new".into(), today - chrono::Duration::days(3));
        let l = lift(&first, &gone, &adopted, today);
        assert_eq!(l[0].feature, "share");
        assert_eq!((l[0].adopters, l[0].non_adopters), (20, 20));
        assert!((l[0].churn_non - 1.0).abs() < 1e-9 && l[0].churn_adopters < 1e-9);
        let edit = l.iter().find(|x| x.feature == "edit").unwrap_or(&l[0]);
        assert!(
            (edit.churn_non - edit.churn_adopters).abs() < 1e-9,
            "no lift for edit"
        );
        let r = ChurnReport {
            lift: l,
            friction: vec![
                ("Rage clicks".into(), 0.4, 0.1),
                ("Errors".into(), 0.1, 0.1),
                (INTERRUPTED_KIND.into(), 0.9, 0.0),
            ],
            last_place: vec![("billing".into(), 3, 0.15, 0.05)],
            by_release: vec![("v2".into(), 4, 0.75)],
            ..ChurnReport::default()
        };
        // Every comparison is kept, however small (D-217), but the
        // requests the visitor stopped.
        let all = comparisons(&r, (20, 20), (20, 20), (40, 20));
        assert_eq!(all.len(), 6, "{all:?}");
        assert_eq!((all[0].kind, all[0].subject.as_str()), ("feature", "share"));
        assert_eq!((all[0].a.n, all[0].b.n), (20, 20));
        assert!(all[0].difference.is_some_and(|d| (d - 1.0).abs() < 1e-9));
        assert_eq!(
            (all[1].kind, all[1].subject.as_str()),
            ("friction", "Rage clicks")
        );
        let v2 = all.iter().find(|c| c.subject == "v2").expect("v2");
        // 3 of the 4 who arrived on it left, 17 of the 36 others.
        assert_eq!((v2.a.n, v2.b.n), (4, 36));
        assert!((v2.b.value - 17.0 / 36.0).abs() < 1e-9, "{v2:?}");
        assert!(v2.interval.is_some_and(|(lo, hi)| lo < 0.0 && hi > 0.5));
    }

    /// The caller's limits, both when both are given; none lists everyone
    /// who has not churned.
    #[test]
    fn quiet_users_are_those_the_caller_asks_for() {
        assert!(Quiet::default().keeps(0, 10, 0));
        let q = Quiet {
            idle_days: Some(8),
            min_drop: Some(1),
        };
        assert!(q.keeps(9, 2, 10));
        assert!(!q.keeps(3, 2, 10), "seen too recently");
        assert!(!q.keeps(9, 10, 10), "as active as before");
        assert!(q.check().is_ok());
        assert!(
            Quiet {
                idle_days: Some(-1),
                min_drop: None
            }
            .check()
            .is_err()
        );
    }

    #[test]
    fn kaplan_meier_counts_recent_users_correctly() {
        // Two churned at day 5 and 10; two still active (censored) at day 3 and 20.
        let lives = [(5, true), (10, true), (3, false), (20, false)];
        let s = survival(&lives, &[0, 4, 5, 10, 30]);
        assert_eq!(s[0], (0, 1.0));
        assert!((s[1].1 - 1.0).abs() < 1e-9);
        // At day 5: 3 at risk (3 is censored before), 1 dies → 2/3.
        assert!((s[2].1 - 2.0 / 3.0).abs() < 1e-9);
        // At day 10: 2 at risk, 1 dies → 2/3 × 1/2.
        assert!((s[3].1 - 1.0 / 3.0).abs() < 1e-9);
        assert!((s[4].1 - 1.0 / 3.0).abs() < 1e-9);
        assert_eq!(survival(&[], &[7]), vec![(7, 1.0)]);
    }
}
