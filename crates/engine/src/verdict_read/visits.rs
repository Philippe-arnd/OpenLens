//! Performance (D-374) of a release or of the days before it: the share of
//! the visits that did well, as the board counts them ([`performance`]).
//! `session_day` for the closed days, whatever the map they were made with,
//! and the `$vital` events for the others.

use chrono::{DateTime, Days, NaiveTime, Utc};
use openlens_query::{QueryEngine, visit_vitals_sql};

use crate::performance::{MEASURED, Visits, good_sql, visits_of, worst_sql};
use crate::{Filters, Result, Span, board_people};

/// What the visits are taken of.
pub(super) struct Part<'a> {
    /// The visits of this release; of every release without one.
    pub release: Option<&'a str>,
    /// From this time.
    pub from: DateTime<Utc>,
    /// To this one, left out. A release is read to now: a few visits may
    /// come after the last event of its list.
    pub to: DateTime<Utc>,
}

/// The visits of each of `parts` in `environment`. None for a part without
/// a measure, and for one with a day that has no value any more: it was
/// counted before these values were kept, and its events are gone.
pub(super) async fn read<const N: usize>(
    q: &QueryEngine,
    project: &str,
    environment: &str,
    now: DateTime<Utc>,
    parts: [Part<'_>; N],
) -> Result<Vec<Option<Visits>>> {
    let Some(oldest) = parts.iter().map(|p| p.from).min() else {
        return Ok(Vec::new());
    };
    let back = (now - oldest).num_days().max(0) + 2;
    let table = ("session_day", "vitals");
    let (rolled, unknown) = board_people::days_with(q, project, now, back, table).await?;
    let mut out = Vec::with_capacity(N);
    for p in parts {
        let (first, last) = (p.from.date_naive(), p.to.date_naive());
        if unknown.iter().any(|d| *d >= first && *d <= last) {
            out.push(None);
            continue;
        }
        let f = Filters {
            environment: environment.to_owned(),
            release: p.release.map(str::to_owned),
            ..Filters::default()
        };
        // A release is named, so its first day can be read whole: from the
        // midnight before that day, which then comes from the daily table.
        let (start, end) = match p.release {
            Some(_) => {
                let before = first.checked_sub_days(Days::new(1)).unwrap_or(first);
                (before.and_time(NaiveTime::MIN).and_utc(), now)
            }
            None => (p.from, p.to),
        };
        let span = Span {
            start: (now - start).num_seconds().max(0),
            end: (now - end).num_seconds().max(0),
        };
        let (skip, closed) = board_people::split_span(&rolled, now, span, &f, "role");
        let mut rows = format!(
            "SELECT session_id, lcp, inp, cls FROM (SELECT session_id, date, {} FROM events \
             WHERE {}{skip} AND event = '$vital' AND session_id IS NOT NULL \
             AND release IS NOT NULL GROUP BY session_id, date) AS e WHERE {MEASURED}",
            visit_vitals_sql(),
            f.clause_span(span, now)?,
        );
        if let Some(w) = closed {
            rows.push_str(&format!(
                " UNION ALL SELECT session_id, lcp, inp, cls FROM session_day \
                 WHERE {w} AND release IS NOT NULL AND {MEASURED}"
            ));
        }
        let sql = format!(
            "SELECT count(*) AS visits, sum(CASE WHEN {good} THEN 1 ELSE 0 END) AS good \
             FROM (SELECT session_id, {worst} FROM ({rows}) AS r GROUP BY session_id) AS v",
            good = good_sql(),
            worst = worst_sql(),
        );
        let got = q.with_params(&f.params()?).sql(project, &sql).await?;
        let visits = got.rows.first().map(visits_of).unwrap_or_default();
        out.push((visits.visits > 0).then_some(visits));
    }
    Ok(out)
}
