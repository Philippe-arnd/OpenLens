//! What one person did over a period (#1404): the days they came, their
//! sessions, the errors they met and the features they used, now and in as
//! many days before. `explore.person` returns it beside the story, whose
//! numbers keep their 90 days.
//!
//! The closed days come from the daily tables (`person_day`, `session_day`)
//! and the others from the events. Both name a person by their own id, with
//! what they did before they signed in. Two numbers and no verdict: what one
//! person does is too little to call a change.

use std::collections::{BTreeMap, BTreeSet};

use chrono::{DateTime, Duration, NaiveDate, Utc};
use openlens_event::daily_id;
use openlens_featuremap::FeatureMap;
use openlens_query::QueryEngine;
use serde::Serialize;

use crate::board_people::{self, on_local_days, split_span};
use crate::filters::Span;
use crate::latest_release::{LatestRelease, arrivals};
use crate::person_story::feature_name;
use crate::{
    ERROR_COUNT, EngineError, Filters, INTERACTION, PagePeriod, Result, float, int, source, text,
};

/// Why somebody measured anonymously has one day at most.
pub const ONE_DAY: &str = "Measured anonymously: the id changes every day, so this is one day at \
                           most, and nothing says what the same person did before or after.";

/// One day of the period.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct Day {
    /// The day, in the zone of the filters.
    pub day: String,
    /// Whether they did something that day; null when it is not known any
    /// more.
    pub active: Option<bool>,
}

/// The errors met on one feature.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct ErrorsOn {
    /// Its key; absent for the errors on no feature.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub key: Option<String>,
    /// Its display name.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub name: Option<String>,
    /// The errors.
    pub errors: i64,
}

/// One feature, now and before.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct Used {
    /// Its key.
    pub key: String,
    /// Its display name.
    pub name: String,
    /// What they did with it in the period.
    pub uses: i64,
    /// The same in as many days before; absent without a period before.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub before: Option<i64>,
    /// The release that came after their last use: they used it before, and
    /// never since. Absent when none came.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub not_since: Option<String>,
}

/// What one person did over a period.
#[derive(Debug, Clone, Serialize)]
pub struct PersonPeriod {
    /// The period read.
    pub period: PagePeriod,
    /// Every day of it, the first one first. For somebody measured
    /// anonymously, only the day they came.
    pub days: Vec<Day>,
    /// Their sessions.
    pub sessions: i64,
    /// Of these, the ones with an error.
    pub sessions_with_errors: i64,
    /// Where the errors happened, the most first.
    pub errors: Vec<ErrorsOn>,
    /// The features used now or before, the most used now first.
    pub features: Vec<Used>,
    /// Why there is one day at most ([`ONE_DAY`]), for somebody measured
    /// anonymously.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub one_day: Option<&'static str>,
    /// The releases could not be read: `not_since` is not known.
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    pub releases_unread: bool,
    /// Closed days (UTC) that the features do not count: their events are
    /// gone, and they were rolled up with another feature map.
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub unavailable_days: Vec<String>,
}

/// The filters for one person: their environment and their days, whoever
/// they are. The days of an id made for one UTC day are those of UTC.
#[must_use]
pub fn filters(f: Filters, who: &str) -> Filters {
    Filters {
        // The team's own people too: this is one person, not a count.
        internal: true,
        role: None,
        release: None,
        tz: if daily_id::is_daily(who) {
            "UTC".into()
        } else {
            f.tz
        },
        ..f
    }
}

/// The rows of the person `$who` over a span: `feature`, `day` (UTC),
/// `events` (what they did), `errors`, and `first_ts` and `last_ts`, null
/// when they did nothing. The days of `rolled` come from `person_day`.
fn rows(
    src: &str,
    rolled: &[NaiveDate],
    f: &Filters,
    span: Span,
    now: DateTime<Utc>,
) -> Result<String> {
    let (skip, table) = split_span(rolled, now, span, f, "role");
    let mut sql = format!(
        "SELECT feature, date AS day, sum(CASE WHEN {INTERACTION} THEN 1 ELSE 0 END) AS events, \
         sum({ERROR_COUNT}) AS errors, \
         min(CASE WHEN {INTERACTION} THEN timestamp END) AS first_ts, \
         max(CASE WHEN {INTERACTION} THEN timestamp END) AS last_ts \
         FROM {src} WHERE {w} AND distinct_id = $who{skip} GROUP BY feature, date",
        w = f.clause_span(span, now)?,
    );
    if let Some(w) = table {
        sql.push_str(&format!(
            " UNION ALL SELECT feature, date AS day, interactions AS events, errors, \
             first_interaction_ts AS first_ts, last_interaction_ts AS last_ts \
             FROM person_day WHERE {w} AND person = $who"
        ));
    }
    Ok(sql)
}

/// One feature of a span: what they did, the errors, and the last time.
#[derive(Default)]
struct Sum {
    uses: i64,
    errors: i64,
    last: Option<i64>,
}

/// [`rows`] added up by feature (none: on no feature).
fn sums(r: &openlens_query::QueryResult) -> BTreeMap<Option<String>, Sum> {
    r.rows
        .iter()
        .map(|r| {
            let sum = Sum {
                uses: int(r, "uses"),
                errors: int(r, "errors"),
                last: r
                    .get("last")
                    .filter(|v| !v.is_null())
                    .map(|_| float(r, "last") as i64),
            };
            (text(r, "feature").filter(|k| !k.is_empty()), sum)
        })
        .collect()
}

/// The rows of `sql`, when there is something to ask.
async fn if_any(
    q: &QueryEngine,
    project: &str,
    sql: Option<&str>,
) -> Result<Option<openlens_query::QueryResult>> {
    match sql {
        Some(sql) => Ok(Some(q.sql(project, sql).await?)),
        None => Ok(None),
    }
}

/// The first of `releases` (the last one first) that came after `last`.
fn next_release(releases: &[LatestRelease], last: i64) -> Option<String> {
    releases
        .iter()
        .rev()
        .find(|r| r.at.timestamp() > last)
        .map(|r| r.release.clone())
}

/// What `who` did over `period`, with the filters `f` ([`filters`]) it was
/// read with.
///
/// # Errors
/// An id that no query can hold, or a failed query.
pub async fn read(
    q: &QueryEngine,
    project: &str,
    map: Option<&(FeatureMap, i64)>,
    f: &Filters,
    period: PagePeriod,
    who: &str,
) -> Result<PersonPeriod> {
    let f = &f.on_days_of(q.daily(project).await?);
    let daily = daily_id::is_daily(who);
    let mut params = f.params()?;
    params
        .set("who", who)
        .map_err(|_| EngineError::InvalidFilter("person"))?;
    let asked = &q.with_params(&params);
    let (now, span) = (period.clock(), period.span());
    // Nothing was before an id made for one day.
    let before = period.span_before().filter(|_| !daily);
    let start = before.map_or(span.start, |b| b.start);
    let from = now - Duration::seconds(start);
    // The first day too, which can be read in part.
    let back = start / 86_400 + 2;

    let version = map.map(|(_, v)| *v);
    let src = source(map.map(|(m, _)| m));
    // The features depend on the map; whether they came, and the sessions
    // with their errors, do not.
    let (by_map, (any_map, unknown), (sessions, _)) = futures::try_join!(
        board_people::interaction_days_back(q, project, version, now, back),
        board_people::days_of_any_map(q, project, now, back),
        board_people::days_with(q, project, now, back, ("session_day", "first_ts")),
    )?;

    let by_feature = |rows: String| {
        format!(
            "SELECT feature, sum(events) AS uses, sum(errors) AS errors, \
             date_part('epoch', max(last_ts)) AS last FROM ({rows}) r GROUP BY feature"
        )
    };
    let now_sql = by_feature(rows(&src, &by_map, f, span, now)?);
    let before_sql = before
        .map(|b| Ok::<_, EngineError>(by_feature(rows(&src, &by_map, f, b, now)?)))
        .transpose()?;
    // After a period that is over, what they used again until now.
    let later = Span {
        start: span.end,
        end: 0,
    };
    let later_sql = (span.end > 0 && !daily)
        .then(|| Ok::<_, EngineError>(by_feature(rows(&src, &by_map, f, later, now)?)))
        .transpose()?;
    let (first, last) = period.bounds();
    let came = format!(
        "SELECT feature, day, events, first_ts, last_ts FROM ({}) c WHERE first_ts IS NOT NULL",
        rows(&src, &any_map, f, span, now)?
    );
    let days_sql = format!(
        "SELECT DISTINCT day FROM {}",
        on_local_days(f, (first.date_naive(), last.date_naive()), "feature", &came)?
    );
    let (skip, table) = split_span(&sessions, now, span, f, "role");
    let mut visits = format!(
        "SELECT session_id, sum({ERROR_COUNT}) AS errors FROM {src} WHERE {w} \
         AND distinct_id = $who AND session_id IS NOT NULL{skip} GROUP BY session_id",
        w = f.clause_span(span, now)?,
    );
    if let Some(w) = table {
        visits.push_str(&format!(
            " UNION ALL SELECT session_id, errors FROM session_day WHERE {w} AND person = $who"
        ));
    }
    let sessions_sql = format!(
        "SELECT count(DISTINCT session_id) AS n, \
         count(DISTINCT CASE WHEN errors > 0 THEN session_id END) AS bad FROM ({visits}) s"
    );
    let (used, earlier, later, active, sessions, releases, unavailable_days) = futures::join!(
        asked.sql(project, &now_sql),
        if_any(asked, project, before_sql.as_deref()),
        if_any(asked, project, later_sql.as_deref()),
        asked.sql(project, &days_sql),
        asked.sql(project, &sessions_sql),
        arrivals(q, project, &f.environment, from, now),
        crate::unavailable::days(q, project, from.date_naive(), &by_map, &[], now),
    );
    let used = sums(&used?);
    let earlier = earlier?.map(|r| sums(&r));
    let later = later?.map(|r| sums(&r)).unwrap_or_default();
    let active: BTreeSet<String> = active?.rows.iter().filter_map(|r| text(r, "day")).collect();
    let unknown: BTreeSet<String> = unknown.iter().map(ToString::to_string).collect();
    let releases_unread = releases.is_err();
    let releases = releases.unwrap_or_default();
    let m = map.map(|(m, _)| m);

    let mut errors: Vec<ErrorsOn> = used
        .iter()
        .filter(|(_, s)| s.errors > 0)
        .map(|(key, s)| ErrorsOn {
            key: key.clone(),
            name: key.as_deref().map(|k| feature_name(m, k)),
            errors: s.errors,
        })
        .collect();
    errors.sort_by(|a, b| b.errors.cmp(&a.errors).then_with(|| a.key.cmp(&b.key)));

    let keys: BTreeSet<&String> = used
        .keys()
        .chain(earlier.iter().flat_map(BTreeMap::keys))
        .flatten()
        .collect();
    let mut features: Vec<Used> = keys
        .into_iter()
        .filter_map(|key| {
            let of = |all: &BTreeMap<Option<String>, Sum>| {
                all.get(&Some(key.clone())).map(|s| (s.uses, s.last))
            };
            let (uses, last) = of(&used).unwrap_or_default();
            let was = earlier.as_ref().map(|all| of(all).unwrap_or_default());
            let last = last.or(was.and_then(|(_, last)| last))?;
            let last = of(&later)
                .and_then(|(_, l)| l)
                .map_or(last, |l| l.max(last));
            Some(Used {
                key: key.clone(),
                name: feature_name(m, key),
                uses,
                before: was.map(|(uses, _)| uses),
                not_since: (!daily).then(|| next_release(&releases, last)).flatten(),
            })
        })
        .collect();
    features.sort_by(|a, b| {
        (b.uses, b.before)
            .cmp(&(a.uses, a.before))
            .then_with(|| a.key.cmp(&b.key))
    });

    let days = match (period.from.parse(), period.to.parse()) {
        (Ok(from), Ok(to)) => each_day(from, to, &active, &unknown, daily),
        _ => Vec::new(),
    };
    let row = sessions?;
    let count = |k| row.rows.first().map_or(0, |r| int(r, k));
    Ok(PersonPeriod {
        period,
        days,
        sessions: count("n"),
        sessions_with_errors: count("bad"),
        errors,
        features,
        one_day: daily.then_some(ONE_DAY),
        releases_unread,
        unavailable_days: unavailable_days?,
    })
}

/// The days `from` to `to`, each `active` or not, or `unknown`. With
/// `came_only`, only those they came on.
fn each_day(
    from: NaiveDate,
    to: NaiveDate,
    active: &BTreeSet<String>,
    unknown: &BTreeSet<String>,
    came_only: bool,
) -> Vec<Day> {
    from.iter_days()
        .take_while(|d| *d <= to)
        .map(|d| {
            let day = d.to_string();
            let active = if active.contains(&day) {
                Some(true)
            } else if unknown.contains(&day) {
                None
            } else {
                Some(false)
            };
            Day { day, active }
        })
        .filter(|d| !came_only || d.active == Some(true))
        .collect()
}

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used)]
    use super::*;

    fn release(name: &str, at: i64) -> LatestRelease {
        LatestRelease {
            release: name.into(),
            from: String::new(),
            at: DateTime::from_timestamp(at, 0).unwrap(),
        }
    }

    /// Not since the release that came next, whatever came after it; nothing
    /// is said of a feature used since the last one.
    #[test]
    fn a_feature_left_is_not_used_since_the_next_release() {
        let all = [release("v3", 300), release("v2", 200), release("v1", 100)];
        assert_eq!(next_release(&all, 150).as_deref(), Some("v2"));
        assert_eq!(next_release(&all, 250).as_deref(), Some("v3"));
        assert_eq!(next_release(&all, 300), None);
        assert_eq!(next_release(&[], 150), None);
    }

    #[test]
    fn a_day_is_active_or_not_or_not_known() {
        let set = |days: &[&str]| days.iter().map(|d| (*d).to_owned()).collect();
        let (from, to) = ("2026-12-01".parse().unwrap(), "2026-12-03".parse().unwrap());
        let (active, unknown) = (set(&["2026-12-01"]), set(&["2026-12-01", "2026-12-03"]));
        let all = each_day(from, to, &active, &unknown, false);
        let said: Vec<_> = all.iter().map(|d| d.active).collect();
        assert_eq!(said, [Some(true), Some(false), None]);
        assert_eq!(each_day(from, to, &active, &unknown, true).len(), 1);
    }
}
