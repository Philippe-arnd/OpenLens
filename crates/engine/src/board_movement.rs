//! What makes the number of people of the board change (#1311): who is new,
//! who came back and who left between the period before and this one. The
//! accounting is that of the shape of use ([`Growth`]), over the board's own
//! window, in the reader's days and with the board's filters.

use openlens_query::Daily;
use serde::Serialize;

use super::*;
use crate::page_period::days_of;
use crate::population::FOLLOWED;
use crate::use_shape::{Change, Growth};

/// The days read before the two periods when nobody is identified: without a
/// first visit kept for each person, their earlier days tell who came back.
/// They are those of the board's known users.
const HISTORY: i64 = 90;

/// Why the totals can be smaller than the number of active people.
const IN_DETAIL: &str = "Only people measured in detail can be followed from one period to the next. These numbers count them alone.";

/// Who came and who left, with totals of their own: `before` + `new` +
/// `back` − `left` = `active`, always.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct Movement {
    /// The people of the period and of the one before, `from` and `to` being
    /// its first and last day.
    #[serde(flatten)]
    pub people: Growth,
    /// Whom it counts, when it is not everyone (D-322).
    #[serde(skip_serializing_if = "Option::is_none")]
    pub note: Option<&'static str>,
}

/// The movement of the window `w`; none when it is compared with nothing.
///
/// A person is *back* when they were known before this period, by their
/// signup or by an earlier day, and not seen in the period before.
///
/// # Errors
/// A failed query, or an invalid filter.
pub(crate) async fn read(
    q: &QueryEngine,
    project: &str,
    f: &Filters,
    people: &board_people::People<'_>,
    w: &board_window::Resolved,
    (identified, daily): (bool, Daily),
) -> Result<Option<Movement>> {
    if !w.compared() {
        return Ok(None);
    }
    let now = people.now;
    let midnight = now.timestamp().rem_euclid(86_400);
    let history = (HISTORY - 1) * 86_400 + midnight;
    let start = if identified {
        w.previous.start
    } else {
        w.previous.start.max(history)
    };
    let rows = people.rows_in(
        f,
        Span {
            start,
            end: w.current.end,
        },
    )?;
    // A row is one UTC day of a person: when it holds the midnight of the
    // reader where a period ends, its first and last events say on which
    // sides of it they came.
    let (middle, first) = (before(now, w.current.start), before(now, w.previous.start));
    let sql = format!(
        "WITH a AS (SELECT distinct_id, \
           max(CASE WHEN last_ts >= {middle} THEN 1 ELSE 0 END) AS here, \
           max(CASE WHEN first_ts < {middle} AND last_ts >= {first} THEN 1 ELSE 0 END) AS previous, \
           max(CASE WHEN first_ts < {first} THEN 1 ELSE 0 END) AS older \
           FROM {rows} WHERE {FOLLOWED} GROUP BY distinct_id) \
         SELECT sum(here) AS active, sum(previous) AS before, sum(here * previous) AS stayed, \
           sum(CASE WHEN here = 1 AND previous = 0 \
                     AND (older = 1 OR coalesce(s.signup < {middle}, false)) THEN 1 ELSE 0 END) AS back \
         FROM a LEFT JOIN (SELECT person, COALESCE(signed_up, first_seen) AS signup FROM persons) s \
           ON a.distinct_id = s.person"
    );
    let rows = q.sql(project, &sql).await?.rows;
    let n = |col: &str| rows.first().map_or(0, |r| int(r, col));
    let (from, to) = days_of(w.current, board_range::zone(&f.tz)?, now);
    let here = Change {
        active: n("active"),
        stayed: n("stayed"),
        back: n("back"),
        gone: 0,
    };
    let earlier = Change {
        active: n("before"),
        gone: n("before") - n("stayed"),
        ..Change::default()
    };
    Ok(Some(Movement {
        people: Growth::between((from.to_string(), to.to_string()), here, earlier),
        note: daily.on().then_some(IN_DETAIL),
    }))
}
