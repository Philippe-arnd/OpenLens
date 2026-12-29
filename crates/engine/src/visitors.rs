//! The board's Visitors block (#709, D-111): the anonymous traffic of the
//! window, per entry page and per channel, with the signup rate of each.
//!
//! - An **anonymous session** is one that starts under an id that is not a
//!   user's: its first event in time, on the stored ids. A visit made
//!   before login still counts after the id was linked, and so does a visit
//!   that ends in a signup or a login (#1164). A session that starts logged
//!   in is not one.
//! - Its **entry page** is the path of its first page view, its
//!   **channel** that page view's landing channel.
//! - A **bounce** is a session with at most one interaction (docs/kpis.md).
//! - **Signed up**: visitors (anonymous ids) linked to a user whose signup
//!   (#707) falls in the window. The rate, signed up ÷ visitors, is a
//!   lower bound: a signup on another device leaves no link.
//! - With anonymous users, the visitors are those of an average day (D-322),
//!   as every number of people: a visitor counts on each day they start a
//!   session. The rate is then made from the days, not from their average.
//!
//! A closed day comes from its `session_day` rows, which keep the stored id
//! each session started with and its first page view (#1207, D-268). The other
//! days come from two scans of their events. One query answers for the pages
//! and the channels (top 10 each).

use chrono::{DateTime, Duration, NaiveDate, Utc};
use openlens_query::QueryEngine;
use serde::Serialize;

use crate::{
    Filters, INTERACTION, NOT_SERVER, Result, Span, USER, before, board_people, int, text,
};

/// One entry page or channel.
#[derive(Debug, Clone, Default, PartialEq, Serialize)]
pub struct VisitorRow {
    /// The page's path, or the channel.
    pub value: String,
    /// Anonymous sessions that started there.
    pub sessions: i64,
    /// Distinct anonymous visitors among them; with anonymous users, those of
    /// an average day.
    pub visitors: i64,
    /// Sessions with at most one interaction.
    pub bounces: i64,
    /// Visitors linked to an account created in the window.
    pub signed_up: i64,
    /// With anonymous users only: `signed_up` ÷ the visitors of all the days,
    /// each counted once a day, before `visitors` is their average.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub signup_rate: Option<f64>,
}

impl VisitorRow {
    /// Share of the sessions that bounced.
    #[must_use]
    pub fn bounce_rate(&self) -> f64 {
        self.bounces as f64 / self.sessions.max(1) as f64
    }

    /// Signed up ÷ visitors (a lower bound).
    #[must_use]
    pub fn signup_rate(&self) -> f64 {
        self.signup_rate
            .unwrap_or_else(|| self.signed_up as f64 / self.visitors.max(1) as f64)
    }
}

/// The Visitors block.
#[derive(Debug, Clone, Default, PartialEq, Serialize)]
pub struct Visitors {
    /// Anonymous sessions with a page view in the window.
    pub sessions: i64,
    /// Of them, bounces.
    pub bounces: i64,
    /// The top 10 entry pages, most visitors first.
    pub pages: Vec<VisitorRow>,
    /// The top 10 channels, most visitors first.
    pub channels: Vec<VisitorRow>,
}

/// Rows read at most: every channel first (a short list), then the pages
/// with the most visitors.
const ROWS: usize = 1_000;

/// The closed days of `span` whose `session_day` rows all say how their
/// session started. A day rolled up before they did (D-268) is read from its
/// events until the background pass rolls it up again. The feature map plays
/// no part in these columns: a day rolled up with any version counts.
async fn days_with_starts(
    q: &QueryEngine,
    project: &str,
    span: Span,
    now: DateTime<Utc>,
) -> Result<Vec<NaiveDate>> {
    let sql = format!(
        "SELECT date, count(*) AS n, count(first_id) AS started FROM session_day \
         WHERE date >= '{}' AND date <= '{}' GROUP BY date",
        (now - Duration::seconds(span.start)).date_naive(),
        openlens_query::last_closed(now),
    );
    Ok(q.sql(project, &sql)
        .await?
        .rows
        .iter()
        .filter(|r| int(r, "n") == int(r, "started"))
        .filter_map(|r| NaiveDate::parse_from_str(&text(r, "date")?, "%Y-%m-%d").ok())
        .collect())
}

/// The block over `span` at `now`, or none when the window has no
/// anonymous session with a page view. `src` is the board's event source.
pub(crate) async fn visitors(
    q: &QueryEngine,
    project: &str,
    f: &Filters,
    span: Span,
    now: DateTime<Utc>,
    src: &str,
) -> Result<Option<Visitors>> {
    // The rollup's roles are the raw ones: with a role, the events answer.
    let rolled = if f.role.is_some() {
        Vec::new()
    } else {
        days_with_starts(q, project, span, now).await?
    };
    let (skip, closed) = board_people::split_span(&rolled, now, span, f, "role");
    let w = format!("{}{skip}", f.clause_span(span, now)?);
    let start = before(now, span.start);
    let until = if span.end > 0 {
        format!(
            " AND COALESCE(p.signed_up, p.first_seen) < {}",
            before(now, span.end)
        )
    } else {
        String::new()
    };
    // With anonymous users, a visitor counts once a day: the one their session
    // started on.
    let daily = q.daily(project).await?.of_all();
    let (began, visitor) = if daily.on() {
        (", min(ts) AS began", "on_day(anon.distinct_id, anon.began)")
    } else {
        ("", "anon.distinct_id")
    };
    // Sessions read on the stored ids (`raw_events`): a linked anonymous
    // id is still anonymous there. Landings read on the board's source,
    // for the typed landing facts; a session id is the same on both. A
    // session holds two stored ids once its visitor signs up: the first in
    // time says how it started, the anonymous one when both are equal
    // (#1164), never the first in alphabetical order. One that crosses
    // midnight has rows on both days, from either source.
    let mut started = format!(
        "SELECT session_id, distinct_id, min(timestamp) AS ts, \
         sum(CASE WHEN {INTERACTION} THEN 1 ELSE 0 END) AS n FROM raw_events \
         WHERE {w} AND session_id IS NOT NULL AND {NOT_SERVER} GROUP BY session_id, distinct_id"
    );
    let mut landed = format!(
        "SELECT session_id, timestamp AS ts, path AS entry, acq_channel AS ch FROM {src} \
         WHERE {w} AND event = '$pageview' AND session_id IS NOT NULL"
    );
    // The closed days are named once: 400 of them take 5,600 characters, and
    // a query is refused above 20,000.
    let closed = match closed {
        None => String::new(),
        Some(days) => {
            started.push_str(
                " UNION ALL SELECT session_id, first_id AS distinct_id, first_ts AS ts, \
                 interactions AS n FROM closed",
            );
            landed.push_str(
                " UNION ALL SELECT session_id, landing_ts AS ts, landing_path AS entry, \
                 landing_channel AS ch FROM closed WHERE landing_ts IS NOT NULL",
            );
            format!("closed AS (SELECT * FROM session_day WHERE {days} AND person <> '$server'), ")
        }
    };
    let sql = format!(
        "WITH {closed}ses AS (SELECT session_id, \
               first_value(distinct_id ORDER BY ts, \
                 CASE WHEN {USER} THEN 1 ELSE 0 END, distinct_id) AS distinct_id, \
               sum(n) AS n{began} FROM ({started}) AS s GROUP BY session_id), \
         anon AS (SELECT * FROM ses WHERE NOT {USER}), \
         land AS (SELECT session_id, first_value(entry ORDER BY ts) AS entry, \
               first_value(ch ORDER BY ts) AS ch FROM ({landed}) AS l GROUP BY session_id), \
         acc AS (SELECT a.anon FROM person_aliases a JOIN persons p ON p.person = a.person \
               WHERE COALESCE(p.signed_up, p.first_seen) >= {start}{until}), \
         v AS (SELECT coalesce(land.entry, '(none)') AS entry, coalesce(land.ch, '(none)') AS ch, \
               {visitor} AS visitor, anon.n AS n, acc.anon AS signed_up \
               FROM anon JOIN land ON land.session_id = anon.session_id \
               LEFT JOIN acc ON acc.anon = anon.distinct_id) \
         SELECT entry, ch, count(*) AS sessions, count(DISTINCT visitor) AS visitors, \
         sum(CASE WHEN n <= 1 THEN 1 ELSE 0 END) AS bounces, \
         count(DISTINCT signed_up) AS signed_up \
         FROM v GROUP BY GROUPING SETS ((entry), (ch)) \
         ORDER BY CASE WHEN ch IS NULL THEN 1 ELSE 0 END, visitors DESC, sessions DESC, entry, ch \
         LIMIT {ROWS}"
    );
    let rows = q.sql(project, &sql).await?.rows;
    // A row is a page's or a channel's: the other column is null.
    let read = |column: &str| -> Vec<VisitorRow> {
        rows.iter()
            .filter_map(|r| {
                let (visitors, signed_up) = (int(r, "visitors"), int(r, "signed_up"));
                let rate = || signed_up as f64 / visitors.max(1) as f64;
                Some(VisitorRow {
                    value: text(r, column)?,
                    sessions: int(r, "sessions"),
                    visitors: span.mean(daily, visitors),
                    bounces: int(r, "bounces"),
                    signed_up,
                    signup_rate: daily.on().then(rate),
                })
            })
            .collect()
    };
    // Every channel is there, so the sessions and bounces of the block are
    // their sums.
    let (mut pages, mut channels) = (read("entry"), read("ch"));
    let sessions = channels.iter().map(|c| c.sessions).sum();
    let bounces = channels.iter().map(|c| c.bounces).sum();
    if sessions == 0 {
        return Ok(None);
    }
    pages.truncate(10);
    channels.truncate(10);
    Ok(Some(Visitors {
        sessions,
        bounces,
        pages,
        channels,
    }))
}
