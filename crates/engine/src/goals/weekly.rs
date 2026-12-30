//! The reads behind the goals' weekly series ([`Weekly`]).

use std::collections::BTreeMap;
use std::future::Future;
use std::hash::{DefaultHasher, Hash, Hasher};
use std::time::Duration;

use chrono::NaiveDate;
use openlens_featuremap::FeatureMap;
use openlens_query::QueryEngine;

use super::{RevenueWeeks, Weekly, fold_adoption, fold_revenue, fold_users, home, monday, users};
use crate::board_blocks::only;
use crate::keylist::among;
use crate::population::{COUNTED_DAYS, FOLLOWED};
use crate::whole::{self, ASK};
use crate::{Filters, Result, float, int, source, text};

/// A part of [`Weekly`], read on its own.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub(crate) enum WeeklyPart {
    /// The daily and monthly users, and the stickiness.
    Users,
    /// The Web Vitals.
    Vitals,
    /// The success of the features.
    Success,
    /// The revenue of the success events.
    Revenue,
    /// The adoption of the features, now too. It counts the weeks' users.
    Adoption,
    /// The *Not great* answers.
    NotGreat,
    /// Performance over the days of Home.
    Performance,
    /// The active people over the days of Home.
    Active,
}

/// Every part.
const EVERY: [WeeklyPart; 8] = [
    WeeklyPart::Users,
    WeeklyPart::Vitals,
    WeeklyPart::Success,
    WeeklyPart::Revenue,
    WeeklyPart::Adoption,
    WeeklyPart::NotGreat,
    WeeklyPart::Performance,
    WeeklyPart::Active,
];

/// Measure [`Weekly`] over the last 16 weeks, every count of people made
/// in SQL (#1184). It reads the events of these weeks, so the server keeps it
/// in proportion to what that cost, one hour at most, as the long numbers of
/// a board (D-266): Goals, Next actions and the digest all ask for it, each
/// time they are opened.
pub async fn weekly(
    q: &QueryEngine,
    project: &str,
    map: Option<&FeatureMap>,
    f: &Filters,
) -> Result<Weekly> {
    let read = weekly_of(q, project, map, f, &EVERY);
    if !q.keeps_long() {
        return read.await;
    }
    kept(q, project, map, f, Box::pin(read)).await
}

/// `read`, or what it gave the last time for the same filters and map.
async fn kept(
    q: &QueryEngine,
    project: &str,
    map: Option<&FeatureMap>,
    f: &Filters,
    read: impl Future<Output = Result<Weekly>>,
) -> Result<Weekly> {
    // Before anything is read: an erasure since then keeps nothing.
    let began = chrono::Utc::now();
    // The first person identified changes who is a user (D-191).
    let anyone = crate::any_person(q, project).await?;
    let mut of_map = DefaultHasher::new();
    format!("{map:?}").hash(&mut of_map);
    let key = format!(
        "{} {f:?} {anyone} {:x}",
        began.date_naive(),
        of_map.finish()
    );
    let kept = q.kept();
    let how_long = |took| {
        if kept.forgotten_since(project, began) {
            Duration::ZERO
        } else {
            crate::long::keep(took)
        }
    };
    let weekly = kept.get(project, "weekly", key, how_long, read).await?;
    Ok(weekly.value)
}

/// These `parts` of [`weekly`]; the others are left empty (D-311).
pub(crate) async fn weekly_of(
    q: &QueryEngine,
    project: &str,
    map: Option<&FeatureMap>,
    f: &Filters,
    parts: &[WeeklyPart],
) -> Result<Weekly> {
    let wants = |part: WeeklyPart| parts.contains(&part);
    let q = &q.with_params(&f.params()?);
    let daily = q.daily(project).await?;
    let src = source(map);
    let w = f.clause(COUNTED_DAYS)?;
    let day = f.day()?;
    // The days of people: those of UTC with anonymous users (D-322).
    let on = f.on_days_of(daily).day()?;
    let user = crate::USER;
    let now = chrono::Utc::now();
    let today = now.date_naive();
    let wk = format!("substr(CAST(date_trunc('week', CAST({on} AS TIMESTAMP)) AS VARCHAR), 1, 10)");
    let days = |id: &str, who: &str| {
        format!("(SELECT {id} AS distinct_id, {on} AS d FROM {src} WHERE {w} AND {who}) x")
    };
    let users = users::users_sql(&days(&format!("on_day(distinct_id, {on})"), user), today);
    // Stickiness follows people over four weeks.
    let followed = (wants(WeeklyPart::Users) && daily.on())
        .then(|| users::users_sql(&days("distinct_id", FOLLOWED), today));
    // The features of the map: an app may send any other name.
    let features: Vec<String> = map
        .map(|m| m.features.iter().map(|x| x.key.clone()).collect())
        .unwrap_or_default();
    let known = among("feature", features.iter().map(String::as_str))?;
    let successes: Vec<String> = map
        .map(|m| {
            m.features
                .iter()
                .filter_map(|x| x.success.clone())
                .collect()
        })
        .unwrap_or_default();
    let succeeds = among("event", successes.iter().map(String::as_str))?;
    let success = (wants(WeeklyPart::Success) && !successes.is_empty()).then(|| {
        format!(
            "SELECT wk, feature, count(*) AS users, sum(s) AS ok FROM \
             (SELECT {wk} AS wk, feature, on_day(distinct_id, {on}) AS distinct_id, \
              max(CASE WHEN {succeeds} THEN 1 ELSE 0 END) AS s \
              FROM {src} WHERE {w} AND {known} AND {user} GROUP BY 1, 2, 3) u \
             GROUP BY wk, feature ORDER BY wk DESC LIMIT {ASK}"
        )
    });
    let vitals = format!(
        "SELECT d, name, approx_percentile_cont(v, 0.75) AS p75 FROM (            SELECT {day} AS d, vital_name AS name, vital_value AS v            FROM {src} WHERE {w} AND event = '$vital' AND {waited}) x          WHERE name IN ('LCP', 'INP', 'CLS') AND v IS NOT NULL GROUP BY d, name",
        waited = crate::vitals::waited()
    );
    // Revenue per day and currency (#714), 16 weeks plus the 30 days the
    // oldest week looks back over; a few hundred rows.
    let revenue = (wants(WeeklyPart::Revenue) && !successes.is_empty())
        .then(|| -> Result<String> {
            Ok(format!(
                "SELECT {day} AS d, {cur} AS cur, sum({amount}) AS amt FROM {src} \
                 WHERE {w142} AND {succeeds} AND {amount} IS NOT NULL GROUP BY 1, 2 LIMIT {ASK}",
                cur = crate::revenue::CURRENCY,
                amount = crate::revenue::AMOUNT,
                w142 = f.clause(142)?,
            ))
        })
        .transpose()?;
    // Feature adoption (#714): users per week and feature, and per
    // feature over 30 days, aggregated in SQL.
    let (adopt_weeks, adopt_30, month) = if features.is_empty() || !wants(WeeklyPart::Adoption) {
        (None, None, None)
    } else {
        (
            Some(format!(
                "SELECT {wk} AS wk, feature, count(DISTINCT on_day(distinct_id, {on})) AS users FROM {src} \
                 WHERE {w} AND {known} AND {user} GROUP BY 1, 2 \
                 ORDER BY wk DESC LIMIT {ASK}"
            )),
            Some(format!(
                "SELECT feature, count(DISTINCT on_day(distinct_id, {on})) AS users FROM {src} \
                 WHERE {w30} AND {known} AND {user} GROUP BY feature \
                 ORDER BY users DESC LIMIT {ASK}",
                w30 = f.clause(30)?,
            )),
            Some(format!(
                "SELECT count(DISTINCT on_day(distinct_id, {on})) AS n FROM {src} \
                 WHERE {w32} AND {user} AND {on} >= '{since}' AND {on} <= '{today}'",
                // A day may start up to 14 hours before its UTC day.
                w32 = f.clause(32)?,
                since = today - chrono::Duration::days(29),
            )),
        )
    };
    let opt = |sql: Option<String>| async move {
        match sql {
            Some(s) => q.sql(project, &s).await.map(Some),
            None => Ok(None),
        }
    };
    let (u, own, v, rev, aw, a30, month, ng, home) = futures::join!(
        opt((wants(WeeklyPart::Users) || wants(WeeklyPart::Adoption)).then_some(users)),
        opt(followed),
        opt(wants(WeeklyPart::Vitals).then_some(vitals)),
        opt(revenue),
        opt(adopt_weeks),
        opt(adopt_30),
        opt(month),
        only(
            wants(WeeklyPart::NotGreat),
            crate::not_great::weeks(q, project, map, f)
        ),
        Box::pin(home::read(
            q,
            project,
            map,
            f,
            (wants(WeeklyPart::Performance), wants(WeeklyPart::Active)),
        )),
    );
    let per_week = users::week_users(&u?.map(|r| r.rows).unwrap_or_default());
    let mut out = fold_users(&per_week, today);
    if let Some(own) = own? {
        users::average(
            &mut out,
            &per_week,
            &users::week_users(&own.rows),
            daily,
            today,
        );
    }
    out.not_great = ng?;
    out.home = home?;
    if let Some(rows) = rev? {
        let cut = whole::cut(&rows);
        let rows: Vec<(String, Option<String>, f64)> = rows
            .rows
            .iter()
            .filter_map(|r| {
                Some((
                    text(r, "d")?,
                    text(r, "cur"),
                    r.get("amt").and_then(serde_json::Value::as_f64)?,
                ))
            })
            .collect();
        out.revenue = fold_revenue(&rows, map.and_then(|m| m.revenue.as_ref()), today);
        if cut {
            out.revenue = RevenueWeeks {
                refused: Some("payments come in too many currencies to be added up".to_owned()),
                ..RevenueWeeks::default()
            };
        }
    }
    if let (Some(weeks), Some(last30), Some(month)) = (aw?, a30?, month?) {
        let month = month.rows.first().map_or(0, |r| int(r, "n"));
        out.adoption_of = month;
        // The latest weeks first: a cut read has whole weeks, fewer of them.
        let (weeks, cut) = whole::whole(weeks, "wk");
        let read_from = weeks.last().and_then(|r| text(r, "wk")).filter(|_| cut);
        let weeks: Vec<(String, String, i64)> = weeks
            .iter()
            .filter_map(|r| Some((text(r, "wk")?, text(r, "feature")?, int(r, "users"))))
            .collect();
        let last30: Vec<(String, i64)> = last30
            .rows
            .iter()
            .filter_map(|r| Some((text(r, "feature")?, int(r, "users"))))
            .collect();
        (out.adoption, out.adoption_now) =
            fold_adoption(&per_week, month, &weeks, &last30, &features, today);
        if let Some(from) = read_from {
            // A week that was not read has no share, not a share of 0.
            for points in out.adoption.values_mut() {
                points.retain(|(wk, _)| *wk >= from);
            }
        }
    }
    // Vitals: daily p75s, averaged per week (an approximation of the weekly p75).
    let mut vit: BTreeMap<(String, NaiveDate), (f64, usize)> = BTreeMap::new();
    for r in &v?.map(|r| r.rows).unwrap_or_default() {
        if let (Some(n), Some(d)) = (text(r, "name"), text(r, "d"))
            && let Ok(day) = NaiveDate::parse_from_str(d.get(..10).unwrap_or(&d), "%Y-%m-%d")
        {
            let e = vit.entry((n, monday(day))).or_default();
            e.0 += float(r, "p75");
            e.1 += 1;
        }
    }
    for ((n, wk), (sum, k)) in vit {
        out.vitals
            .entry(n)
            .or_default()
            .push((wk.format("%Y-%m-%d").to_string(), sum / k as f64));
    }
    if let Some(sql) = success {
        // As above: whole weeks, the latest ones.
        let (rows, _) = whole::whole(q.sql(project, &sql).await?, "wk");
        for r in rows.iter().rev() {
            if let (Some(wk), Some(feat)) = (text(r, "wk"), text(r, "feature")) {
                let share = int(r, "ok") as f64 / int(r, "users").max(1) as f64;
                out.success.entry(feat).or_default().push((wk, share));
            }
        }
    }
    Ok(out)
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A weekly series that took `ms` to read, told by its `adoption_of`.
    async fn slowly(n: i64, ms: u64) -> Result<Weekly> {
        openlens_query::ran_for(Duration::from_millis(ms));
        Ok(Weekly {
            adoption_of: n,
            ..Weekly::default()
        })
    }

    /// Three pages ask for it: on a large app, one read serves them. A light
    /// one is read each time, and an erasure leaves nothing.
    #[tokio::test]
    async fn the_weeks_are_read_once_for_every_page_that_shows_them() {
        let dir = tempfile::tempdir().unwrap();
        let q = QueryEngine::new(dir.path(), openlens_query::Limits::default()).keeping_long();
        let f = Filters::default();
        let map = FeatureMap::default();
        let read = async |map: Option<&FeatureMap>, f: &Filters, n, ms| {
            let weekly = kept(&q, "p", map, f, Box::pin(slowly(n, ms))).await;
            weekly.unwrap().adoption_of
        };
        assert_eq!(read(None, &f, 1, 1).await, 1);
        assert_eq!(read(None, &f, 2, 500).await, 2, "a light one is not kept");
        assert_eq!(read(None, &f, 3, 500).await, 2);
        let admins = Filters {
            role: Some("admin".into()),
            ..f.clone()
        };
        assert_eq!(read(None, &admins, 4, 500).await, 4);
        assert_eq!(read(Some(&map), &f, 5, 500).await, 5);
        q.kept().forget("p");
        assert_eq!(read(None, &f, 6, 500).await, 6);
    }
}
