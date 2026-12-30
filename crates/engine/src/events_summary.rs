//! The numbers of the event list (#1402): for the filters of the list, how
//! many events there are in all, on each day, and since the latest release of
//! the period. They read the events themselves, with the clause of the list,
//! so the total is the number of its lines.

use std::collections::BTreeMap;

use chrono::{Duration, NaiveDate};
use openlens_featuremap::FeatureMap;
use openlens_query::QueryEngine;
use serde::Serialize;

use crate::capacity::EVENT_RETENTION_DAYS;
use crate::events::{narrowed, window};
use crate::latest_release::{LatestRelease, latest_release_in};
use crate::{EventQuery, Filters, PagePeriod, Result, int, source, text};

/// The events of one day.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct EventDay {
    /// The day, in the zone of the filters.
    pub day: String,
    /// Its events.
    pub count: i64,
}

/// What the event list holds in all, whatever its order and its page.
#[derive(Debug, Clone, Serialize)]
pub struct EventsSummary {
    /// The period read.
    pub period: PagePeriod,
    /// The events of the period.
    pub total: i64,
    /// Every day of the period, the first one first: 0 without an event. A
    /// day whose events are no longer kept is absent.
    pub days: Vec<EventDay>,
    /// The latest release that came in the period; none when none did.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub release: Option<LatestRelease>,
    /// The events since it came; absent without one.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub since_release: Option<i64>,
    /// The releases could not be read: one may have come.
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    pub release_unread: bool,
}

/// The numbers of the list `eq` over `period`. Its days, its order, its
/// cursor and its limit are not read.
///
/// # Errors
/// A bad filter or a failed query.
pub async fn events_summary(
    q: &QueryEngine,
    project: &str,
    f: &Filters,
    map: Option<&FeatureMap>,
    eq: &EventQuery,
    period: PagePeriod,
) -> Result<EventsSummary> {
    let (from, until) = period.bounds();
    let now = chrono::Utc::now();
    let ended = (from, (period.span().end > 0).then_some(until));
    let release = latest_release_in(q, project, &f.environment, ended, now).await;
    let release_unread = release.is_err();
    let release = release.ok().flatten();

    let mut params = f.params()?;
    let w = narrowed(eq, window(f, &period, eq)?, &mut params)?;
    // The days are those of the period: of UTC with anonymous users.
    let day = f.on_days_of(q.daily(project).await?).day()?;
    let since = release.as_ref().map_or_else(
        || "0".to_owned(),
        |r| {
            let at = crate::before(r.at, 0);
            format!("sum(CASE WHEN timestamp >= {at} THEN 1 ELSE 0 END)")
        },
    );
    let sql = format!(
        "SELECT {day} AS day, count(*) AS n, {since} AS since FROM {} WHERE {w} GROUP BY 1",
        source(map)
    );
    let rows = q.with_params(&params).sql(project, &sql).await?.rows;

    let kept = (now - Duration::days(EVENT_RETENTION_DAYS)).date_naive();
    let mut days: BTreeMap<String, i64> = BTreeMap::new();
    if let (Ok(first), Ok(last)) = (
        period.from.parse::<NaiveDate>(),
        period.to.parse::<NaiveDate>(),
    ) {
        days = first
            .max(kept)
            .iter_days()
            .take_while(|d| *d <= last)
            .map(|d| (d.to_string(), 0))
            .collect();
    }
    for r in &rows {
        if let Some(day) = text(r, "day") {
            *days.entry(day).or_default() += int(r, "n");
        }
    }
    Ok(EventsSummary {
        total: rows.iter().map(|r| int(r, "n")).sum(),
        since_release: release
            .is_some()
            .then(|| rows.iter().map(|r| int(r, "since")).sum()),
        days: days
            .into_iter()
            .map(|(day, count)| EventDay { day, count })
            .collect(),
        period,
        release,
        release_unread,
    })
}
