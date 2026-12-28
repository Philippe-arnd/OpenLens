//! *Traffic stopped* (#256, #1151, D-196): an alert for the team when a
//! regular flow of events dries up. It never says that the app is down:
//! only the probe does.

use chrono::{DateTime, Datelike, Duration, NaiveDateTime, Timelike, Utc};
use openlens_meta::{Meta, Project};
use openlens_query::QueryEngine;
use serde_json::Value;

use super::track;
use crate::commands::Host;

/// The incident's rule.
const RULE: &str = "traffic";
/// The usual level needs events at this hour and weekday in at least this
/// many of the last [`WEEKS`] weeks, so one busy session is not a habit.
const REGULAR_WEEKS: i64 = 3;
/// Weeks the usual level is read from.
const WEEKS: f64 = 4.0;
/// Fewer events an hour than this is a quiet hour: silence says nothing.
const MIN_PER_HOUR: f64 = 12.0;

/// What the events say about the traffic now.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Traffic {
    /// The events could not be read: nothing is known, nothing changes.
    Unread,
    /// This hour of the week has no usual level: no silence is unusual.
    NoUsualLevel,
    /// This hour has a usual level, and this is how the silence compares.
    Usual {
        /// No event for much longer than usual.
        stopped: bool,
        /// The silence and the usual level, in words.
        cause: String,
    },
}

impl Traffic {
    /// The traffic stopped.
    #[must_use]
    pub fn stopped(&self) -> bool {
        matches!(self, Self::Usual { stopped: true, .. })
    }
}

/// Has the traffic stopped for much longer than usual at this hour and
/// weekday? It takes 4 weeks of history, and at this hour and weekday 12
/// events an hour on average and some in 3 of the 4 weeks, to know a usual
/// level.
///
/// `offline` is when the server itself was last without a network (Unix
/// seconds, #1162): no event could arrive before, so the silence starts
/// there.
pub async fn traffic_stopped(query: &QueryEngine, project: &str, offline: Option<i64>) -> Traffic {
    traffic_stopped_at(query, project, offline, Utc::now()).await
}

/// [`traffic_stopped`] at `now`.
pub async fn traffic_stopped_at(
    query: &QueryEngine,
    project: &str,
    offline: Option<i64>,
    now: DateTime<Utc>,
) -> Traffic {
    let since = (now - Duration::days(29)).format("%Y-%m-%d");
    let today = now.format("%Y-%m-%d");
    let (h, dow) = (now.hour(), now.weekday().num_days_from_sunday());
    let then = format!(
        "date < '{today}' AND date_part('hour', timestamp) = {h} AND date_part('dow', timestamp) = {dow}"
    );
    let sql = format!(
        "SELECT min(date) AS first, \
         count(CASE WHEN {then} THEN 1 END) AS same, \
         count(DISTINCT CASE WHEN {then} THEN date END) AS weeks, \
         CAST(max(timestamp) AS VARCHAR) AS last \
         FROM raw_events WHERE date >= '{since}' AND environment NOT IN ('bot', 'agent') AND event NOT IN ('$request_stats', '$runtime_stats', '$client_stats', '$trace_filter')"
    );
    let Ok(r) = query.sql(project, &sql).await else {
        return Traffic::Unread;
    };
    let Some(row) = r.rows.first() else {
        return Traffic::Unread;
    };
    let number = |k: &str| row.get(k).and_then(Value::as_i64).unwrap_or(0);
    let month_ago = (now - Duration::days(27)).format("%Y-%m-%d").to_string();
    // No event at all in four weeks, or too short a history.
    if row
        .get("first")
        .and_then(Value::as_str)
        .is_none_or(|first| first > month_ago.as_str())
    {
        return Traffic::NoUsualLevel;
    }
    let per_hour = number("same") as f64 / WEEKS;
    if per_hour < MIN_PER_HOUR || number("weeks") < REGULAR_WEEKS {
        return Traffic::NoUsualLevel;
    }
    let Some(last) = row.get("last").and_then(Value::as_str).and_then(parse) else {
        return Traffic::Unread;
    };
    let window = (5.0 * 60.0 / per_hour).clamp(3.0, 120.0);
    let last = offline
        .and_then(|at| DateTime::from_timestamp(at, 0))
        .map_or(last, |back| last.max(back.naive_utc()));
    let idle = (now.naive_utc() - last).num_seconds() as f64 / 60.0;
    Traffic::Usual {
        stopped: idle > window,
        cause: format!(
            "no event for {idle:.0} min; usually about {per_hour:.0} an hour at this time"
        ),
    }
}

/// A stored time, to the second.
fn parse(s: &str) -> Option<NaiveDateTime> {
    let s = s.get(..19)?.replace('T', " ");
    NaiveDateTime::parse_from_str(&s, "%Y-%m-%d %H:%M:%S").ok()
}

/// Open, keep or close the *traffic stopped* incident, as `seen` says. An
/// hour without a usual level closes it with no message: nobody knows that
/// the traffic is back.
pub async fn track_traffic<H: Host>(host: &H, p: &Project, seen: &Traffic) {
    match seen {
        Traffic::Unread => {}
        Traffic::NoUsualLevel => close(host.meta(), &p.id),
        Traffic::Usual { stopped, cause } => {
            Box::pin(track(host, &p.id, &p.name, RULE, *stopped, cause, 0)).await;
        }
    }
}

fn close(meta: &Meta, project: &str) {
    if let Some((id, _, _)) = meta.open_incident(project, RULE).ok().flatten() {
        let _ = meta.end_incident(id, Utc::now().timestamp());
    }
}
