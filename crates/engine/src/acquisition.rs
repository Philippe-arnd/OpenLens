//! Where users come from, judged by what they do next (#226): per channel,
//! source or campaign (first or last touch), the users, the share reaching
//! the value moment (a success event), coming back on another day, and
//! churned. Last touch ignores direct visits (a bookmark does not undo
//! the campaign that brought the user).
//!
//! Anonymous visitors who were never linked to a user are not users
//! (#708, D-111): they are counted as `visitors`, next to the users whose
//! signup (#707) falls in the window, `signed_up`. Every count is made in
//! SQL, so the engine's row cap never cuts a row.
//!
//! People signed in anonymously are in neither count (D-322): nobody can
//! say that two of their days are the same person's, and this table is about
//! what people do after they came.

use chrono::Utc;
use openlens_featuremap::FeatureMap;
use openlens_query::QueryEngine;
use serde::Serialize;

use crate::keylist::among;
use crate::{Filters, NOT_SERVER, Result, Span, before, int, source, text};

/// Whom the rows leave out in an app with anonymous users (D-322): what the
/// page and the answer say.
pub const SIGNED_IN_ANONYMOUSLY: &str = "People signed in anonymously are neither users nor \
    visitors here: their id is new every day, so nobody can say where they first came from or \
    whether they came back.";

/// One row of the acquisition table.
#[derive(Debug, Clone, Default, Serialize, PartialEq)]
pub struct AcquisitionRow {
    /// Channel, source or campaign.
    pub value: String,
    /// Identified users whose touch it was.
    pub users: i64,
    /// Anonymous visitors whose touch it was and who were never linked to
    /// a user (#708). For an app with anonymous users, those of an average
    /// day, without the ones who signed in that day (D-322).
    pub visitors: i64,
    /// The visitors before the average, each counted once a day: what a rate
    /// is made from. The same as `visitors` for any other app.
    #[serde(skip)]
    pub visitor_days: i64,
    /// The average that `visitors` rounds, with anonymous users only: what a
    /// sum of rows adds up.
    #[serde(skip)]
    pub visitors_average: Option<f64>,
    /// Of the users, those whose signup falls in the window (#707).
    pub signed_up: i64,
    /// `signed_up / (visitors + signed_up)`: a lower bound, since a
    /// signup on another device leaves no link (D-111). Made from
    /// `visitor_days`.
    pub signup_rate: f64,
    /// Of the users, reached a success event.
    pub reached: i64,
    /// Of the users, active on two days or more.
    pub returned: i64,
    /// Users old enough to judge churn (first seen before the churn window).
    pub judged: i64,
    /// Of those, inactive for longer than the churn window now.
    pub churned: i64,
}

impl AcquisitionRow {
    /// Share reaching the value moment.
    #[must_use]
    pub fn value_rate(&self) -> f64 {
        self.reached as f64 / self.users.max(1) as f64
    }
}

/// The visitors of all `rows` together. With anonymous users, the averages are
/// added up before they are rounded: each row shows at least 1.
#[must_use]
pub fn never_linked(rows: &[AcquisitionRow]) -> i64 {
    let each = |r: &AcquisitionRow| r.visitors_average.unwrap_or(r.visitors as f64);
    crate::population::whole(rows.iter().map(each).sum())
}

/// What the rows are grouped by.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Touch {
    /// The first landing with a channel.
    First,
    /// The latest landing that was not direct.
    Last,
}

/// Per-touch rows (last 90 days).
pub async fn acquisition(
    q: &QueryEngine,
    project: &str,
    map: Option<&FeatureMap>,
    f: &Filters,
    by: &str,
    touch: Touch,
) -> Result<Vec<AcquisitionRow>> {
    let q = &q.with_params(&f.params()?);
    let src = source(map);
    let now = Utc::now();
    let w = f.clause_at(90, now)?;
    let start = before(now, 90 * 86_400);
    // The landing's facts are typed columns (#482, D-039).
    let key = match by {
        "source" => "acq_utm_source",
        "campaign" => "acq_utm_campaign",
        "referrer" => "acq_ref_host",
        _ => "acq_channel",
    };
    // First touch: the first landing with a channel. Last touch: the
    // latest landing that was not direct, else a direct one.
    let order = match touch {
        Touch::First => "timestamp",
        Touch::Last => "CASE WHEN acq_channel = 'direct' THEN 1 ELSE 0 END, timestamp DESC",
    };
    let successes: Vec<String> = map
        .map(|m| {
            m.features
                .iter()
                .filter_map(|x| x.success.clone())
                .collect()
        })
        .unwrap_or_default();
    let ok = if successes.is_empty() {
        "feature IS NOT NULL".to_owned()
    } else {
        among("event", successes.iter().map(String::as_str))?
    };
    let churn = map.map_or(14, |m| i64::from(m.churn_days()));
    // Who is a user: the one rule (docs/kpis.md, D-191). Coming back and
    // churn follow people, so somebody anonymous is neither (D-322).
    let known = "is_followed(u.distinct_id)";
    // With anonymous users, a visitor counts once a day, and not on a day
    // they signed in: both ids of that day hold the same hash.
    let daily = q.daily(project).await?;
    let (signed_in, join, or_signed_in, times) = if daily.on() {
        (
            ", i AS (SELECT DISTINCT on_day(distinct_id, first_ts) AS who FROM u \
               WHERE is_user(distinct_id))",
            " LEFT JOIN i ON i.who = on_day(u.distinct_id, u.first_ts)",
            " OR i.who IS NOT NULL",
            "u.days",
        )
    } else {
        ("", "", "", "1")
    };
    let sql = format!(
        "WITH t AS (SELECT distinct_id, first_value({key} ORDER BY {order}) AS v FROM {src} \
               WHERE {w} AND event = '$pageview' AND acq_channel IS NOT NULL GROUP BY distinct_id), \
         u AS (SELECT distinct_id, count(DISTINCT date) AS days, max(CASE WHEN {ok} THEN 1 ELSE 0 END) AS ok, \
               min(timestamp) AS first_ts, max(timestamp) AS last_ts \
               FROM {src} WHERE {w} AND {NOT_SERVER} GROUP BY distinct_id), \
         s AS (SELECT person, COALESCE(signed_up, first_seen) AS signup FROM persons){signed_in} \
         SELECT coalesce(t.v, '(none)') AS g, \
         sum(CASE WHEN {known} THEN 1 ELSE 0 END) AS users, \
         sum(CASE WHEN is_user(u.distinct_id){or_signed_in} THEN 0 ELSE {times} END) AS visitors, \
         sum(CASE WHEN {known} AND s.signup >= {start} THEN 1 ELSE 0 END) AS signed_up, \
         sum(CASE WHEN {known} THEN u.ok ELSE 0 END) AS reached, \
         sum(CASE WHEN {known} AND u.days >= 2 THEN 1 ELSE 0 END) AS returned, \
         sum(CASE WHEN {known} AND u.first_ts < now() - INTERVAL '{churn} days' THEN 1 ELSE 0 END) AS judged, \
         sum(CASE WHEN {known} AND u.first_ts < now() - INTERVAL '{churn} days' \
             AND u.last_ts < now() - INTERVAL '{churn} days' THEN 1 ELSE 0 END) AS churned \
         FROM u JOIN t ON t.distinct_id = u.distinct_id LEFT JOIN s ON s.person = u.distinct_id{join} \
         GROUP BY 1"
    );
    let (span, all) = (Span::days(90), daily.of_all());
    let mut out: Vec<AcquisitionRow> = q
        .sql(project, &sql)
        .await?
        .rows
        .iter()
        .map(|r| {
            let (visitor_days, signed_up) = (int(r, "visitors"), int(r, "signed_up"));
            AcquisitionRow {
                value: text(r, "g").unwrap_or_else(|| "(none)".into()),
                users: int(r, "users"),
                visitors: span.mean(all, visitor_days),
                visitor_days,
                visitors_average: all.on().then(|| span.average(all, visitor_days)),
                signed_up,
                signup_rate: if visitor_days + signed_up > 0 {
                    signed_up as f64 / (visitor_days + signed_up) as f64
                } else {
                    0.0
                },
                reached: int(r, "reached"),
                returned: int(r, "returned"),
                judged: int(r, "judged"),
                churned: int(r, "churned"),
            }
        })
        .collect();
    out.sort_by(|a, b| {
        b.value_rate()
            .total_cmp(&a.value_rate())
            .then(b.users.cmp(&a.users))
            .then(a.value.cmp(&b.value))
    });
    Ok(out)
}
