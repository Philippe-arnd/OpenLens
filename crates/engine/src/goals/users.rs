//! The active users behind the goals' weekly series, counted in SQL: a few
//! rows per week whatever the number of users (#1184).

use std::collections::{BTreeMap, HashMap};

use chrono::{DateTime, Duration, NaiveDate, NaiveTime, Utc};
use openlens_query::Daily;

use super::{Weekly, monday};
use crate::int;

/// The active users of one week, counted in SQL ([`users_sql`]).
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct WeekUsers {
    /// The distinct users of each of its days, added up.
    pub daily: i64,
    /// Its distinct users.
    pub users: i64,
    /// The distinct users of the four weeks it ends.
    pub month: i64,
}

/// The first Monday since 1970, from which [`users_sql`] counts weeks.
const FIRST_MONDAY: &str = "1970-01-05";

/// [`WeekUsers`] per week with an active user in its four weeks, a few
/// rows whatever the number of users (#1184): `days` is a table of the
/// active users' days (`distinct_id`, `d`, a day as text). Each user's
/// week is counted in the four months it belongs to. A day after `today`
/// (a time zone ahead of UTC) is no day of its week yet.
pub(super) fn users_sql(days: &str, today: NaiveDate) -> String {
    format!(
        "SELECT wk + back AS week, sum(CASE WHEN back = 0 THEN days ELSE 0 END) AS daily, \
         sum(CASE WHEN back = 0 THEN 1 ELSE 0 END) AS users, count(DISTINCT distinct_id) AS month \
         FROM (SELECT distinct_id, wk, sum(CASE WHEN d <= '{today}' THEN 1 ELSE 0 END) AS days \
           FROM (SELECT DISTINCT distinct_id, d, \
                 (CAST(d AS DATE) - CAST('{FIRST_MONDAY}' AS DATE)) / 7 AS wk FROM {days}) a \
           GROUP BY distinct_id, wk) u \
         CROSS JOIN (VALUES (0), (1), (2), (3)) AS v(back) GROUP BY 1"
    )
}

/// The rows of [`users_sql`], per Monday.
pub(super) fn week_users(
    rows: &[serde_json::Map<String, serde_json::Value>],
) -> BTreeMap<NaiveDate, WeekUsers> {
    let first = NaiveDate::parse_from_str(FIRST_MONDAY, "%Y-%m-%d").unwrap_or_default();
    rows.iter()
        .filter_map(|r| {
            let w = WeekUsers {
                daily: int(r, "daily"),
                users: int(r, "users"),
                month: int(r, "month"),
            };
            let days = chrono::Duration::try_weeks(int(r, "week"))?;
            Some((first.checked_add_signed(days)?, w))
        })
        .collect()
}

/// Fold the users of each week into weekly DAU, MAU and stickiness (pure).
#[must_use]
pub fn fold_users(per_week: &BTreeMap<NaiveDate, WeekUsers>, today: NaiveDate) -> Weekly {
    let this = monday(today);
    let mut w = Weekly::default();
    for i in (0..12).rev() {
        let wk = this - chrono::Duration::weeks(i);
        let Some(u) = per_week.get(&wk).filter(|u| u.month > 0) else {
            continue;
        };
        // The days of the week so far.
        let days = ((today - wk).num_days() + 1).clamp(1, 7);
        let dau = u.daily as f64 / days as f64;
        let key = wk.format("%Y-%m-%d").to_string();
        w.dau.push((key.clone(), dau));
        w.mau.push((key.clone(), u.month as f64));
        w.stickiness.push((key, dau / u.month as f64));
    }
    w
}

/// The MAU and stickiness of `w` with anonymous users (D-322): `days` holds
/// each person once a day, so the MAU is the average of the four weeks' days,
/// and stickiness, which follows people, is of `followed` alone (pure).
pub(super) fn average(
    w: &mut Weekly,
    days: &BTreeMap<NaiveDate, WeekUsers>,
    followed: &BTreeMap<NaiveDate, WeekUsers>,
    daily: Daily,
    now: DateTime<Utc>,
) {
    let today = now.date_naive();
    (w.mau, w.stickiness) = (Vec::new(), Vec::new());
    for (wk, u) in days.iter().filter(|(_, u)| u.month > 0) {
        let key = wk.format("%Y-%m-%d").to_string();
        if !w.dau.iter().any(|(k, _)| *k == key) {
            continue;
        }
        let ago = |d: NaiveDate| (now.naive_utc() - d.and_time(NaiveTime::MIN)).num_seconds();
        let month = Duration::weeks(3);
        let n = daily.days(ago(*wk - month), ago(*wk + Duration::weeks(1)).max(0));
        w.mau.push((key.clone(), u.month as f64 / n as f64));
        if let Some(f) = followed.get(wk).filter(|f| f.month > 0) {
            let days = ((today - *wk).num_days() + 1).clamp(1, 7);
            w.stickiness
                .push((key, f.daily as f64 / days as f64 / f.month as f64));
        }
    }
}

/// Weekly adoption shares per feature: (Monday, share) points.
pub type AdoptionSeries = BTreeMap<String, Vec<(String, f64)>>;

/// Fold feature use into adoption (pure, #714): `active` are the active
/// users of each week, `month` those of the last 30 days, `weekly` the
/// (Monday, feature, users) rows and `last30` the (feature, users) of the
/// last 30 days. Each share is over the active users of the same week or
/// 30 days.
#[must_use]
pub fn fold_adoption(
    active: &BTreeMap<NaiveDate, WeekUsers>,
    month: i64,
    weekly: &[(String, String, i64)],
    last30: &[(String, i64)],
    features: &[String],
    today: NaiveDate,
) -> (AdoptionSeries, BTreeMap<String, f64>) {
    let used: HashMap<(&str, &str), i64> = weekly
        .iter()
        .map(|(wk, f, n)| ((wk.get(..10).unwrap_or(wk), f.as_str()), *n))
        .collect();
    let this = monday(today);
    let mut series: BTreeMap<String, Vec<(String, f64)>> = BTreeMap::new();
    let mut now: BTreeMap<String, f64> = BTreeMap::new();
    for f in features {
        let mut pts = Vec::new();
        for i in (0..12).rev() {
            let wk = this - chrono::Duration::weeks(i);
            let active = active.get(&wk).map_or(0, |w| w.users);
            if active == 0 {
                continue;
            }
            let key = wk.format("%Y-%m-%d").to_string();
            let n = used.get(&(key.as_str(), f.as_str())).copied().unwrap_or(0);
            pts.push((key, (n as f64 / active as f64).min(1.0)));
        }
        series.insert(f.clone(), pts);
        if month > 0 {
            let n = last30.iter().find(|(k, _)| k == f).map_or(0, |(_, n)| *n);
            now.insert(f.clone(), (n as f64 / month as f64).min(1.0));
        }
    }
    (series, now)
}
