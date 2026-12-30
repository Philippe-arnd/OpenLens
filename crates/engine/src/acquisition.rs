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

use crate::accounts::MIN_USERS;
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
    /// By channel only: the campaigns or sites most people came from, 3 at
    /// most. One that brought fewer than 3 people is never named: it could
    /// point to one of them (D-392).
    pub names: Vec<AcquisitionName>,
    /// By channel only: the people of the row whose campaign or site is not
    /// in `names`, or not known.
    pub others: i64,
}

/// A campaign or a site behind a channel.
#[derive(Debug, Clone, Default, Serialize, PartialEq, Eq)]
pub struct AcquisitionName {
    /// `campaign`, or `host` when the landing named no campaign.
    pub kind: String,
    /// The campaign or the site's host, as the landing gave it.
    pub name: String,
    /// Users and visitors who came from it, counted as in the row.
    pub people: i64,
}

/// From a visit to a habit, for the whole project: every step but the first
/// is made of the accounts created in the period. The people without a known
/// landing count too, so the rows can add up to less.
#[derive(Debug, Clone, Default, Serialize, PartialEq)]
pub struct AcquisitionSteps {
    /// Visitors never linked to a user, counted as in the rows.
    pub visitors: i64,
    /// Users whose signup falls in the period (#707).
    pub accounts: i64,
    /// `accounts / (visitors + accounts)`, a lower bound, made from the
    /// visitors before their average as in the rows.
    pub signup_rate: f64,
    /// Of the accounts, reached a success event.
    pub first_success: i64,
    /// Of the accounts, active on two days or more.
    pub came_back: i64,
    /// Of the accounts, those whose landing is not known: they are in no row.
    pub accounts_without_landing: i64,
    /// Most of the visitors carry an id of one day (cookieless mode): nobody
    /// is linked to the account they create, and the page gives no share.
    #[serde(skip)]
    pub cookieless: bool,
}

/// The rows, and the steps of the whole project beside them.
#[derive(Debug, Clone, Default, Serialize, PartialEq)]
pub struct AcquisitionReport {
    /// Per channel, source, campaign, referrer or first page.
    pub rows: Vec<AcquisitionRow>,
    /// The whole project.
    pub steps: AcquisitionSteps,
    /// By page only: there are more pages than the [`MAX_PAGES`] listed.
    pub more_pages: bool,
}

/// The pages listed at most, those that brought the most people.
pub const MAX_PAGES: usize = 200;

/// Names given per channel at most.
const NAMES: usize = 3;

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
///
/// # Errors
/// When the events cannot be read.
pub async fn acquisition(
    q: &QueryEngine,
    project: &str,
    map: Option<&FeatureMap>,
    f: &Filters,
    by: &str,
    touch: Touch,
) -> Result<Vec<AcquisitionRow>> {
    Ok(acquisition_report(q, project, map, f, by, touch)
        .await?
        .rows)
}

/// `signed_up / (visitors + signed_up)`; 0 with nobody.
fn signup_rate(visitor_days: i64, signed_up: i64) -> f64 {
    if visitor_days + signed_up > 0 {
        signed_up as f64 / (visitor_days + signed_up) as f64
    } else {
        0.0
    }
}

/// [`acquisition`] with the steps of the whole project, in one read.
///
/// # Errors
/// When the events cannot be read.
pub async fn acquisition_report(
    q: &QueryEngine,
    project: &str,
    map: Option<&FeatureMap>,
    f: &Filters,
    by: &str,
    touch: Touch,
) -> Result<AcquisitionReport> {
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
        // As the Pages screen groups them.
        "page" => "path",
        _ => "acq_channel",
    };
    // First touch: the first landing with a channel. Last touch: the
    // latest landing that was not direct, else a direct one.
    let order = match touch {
        Touch::First => "timestamp",
        Touch::Last => "CASE WHEN acq_channel = 'direct' THEN 1 ELSE 0 END, timestamp DESC",
    };
    // The names behind a channel come from the same landing as the channel.
    let (landed, named) = if key == "acq_channel" {
        (
            format!(
                ", first_value(acq_utm_campaign ORDER BY {order}) AS campaign, \
                 first_value(acq_ref_host ORDER BY {order}) AS host"
            ),
            "CASE WHEN t.campaign <> '' THEN 'campaign' WHEN t.host <> '' THEN 'host' END AS kind, \
             CASE WHEN t.campaign <> '' THEN t.campaign WHEN t.host <> '' THEN t.host END AS name",
        )
    } else {
        (
            String::new(),
            "CAST(NULL AS VARCHAR) AS kind, CAST(NULL AS VARCHAR) AS name",
        )
    };
    let limit = if by == "page" {
        // One more to know that there are more, and one without a landing.
        format!(" LIMIT {}", MAX_PAGES + 2)
    } else {
        String::new()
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
    let (signed_in, join, or_signed_in, and_signed_out, times) = if daily.on() {
        (
            ", i AS (SELECT DISTINCT on_day(distinct_id, first_ts) AS who FROM u \
               WHERE is_user(distinct_id))",
            " LEFT JOIN i ON i.who = on_day(u.distinct_id, u.first_ts)",
            " OR i.who IS NOT NULL",
            " AND i.who IS NULL",
            "u.days",
        )
    } else {
        ("", "", "", "", "1")
    };
    // Per group and name first, then the groups over their names and the
    // project over its groups. A group without a value has no landing: it is
    // in the totals only.
    let sql = format!(
        "WITH t AS (SELECT distinct_id, first_value({key} ORDER BY {order}) AS v{landed} FROM {src} \
               WHERE {w} AND event = '$pageview' AND acq_channel IS NOT NULL GROUP BY distinct_id), \
         u AS (SELECT distinct_id, count(DISTINCT date) AS days, max(CASE WHEN {ok} THEN 1 ELSE 0 END) AS ok, \
               min(timestamp) AS first_ts, max(timestamp) AS last_ts \
               FROM {src} WHERE {w} AND {NOT_SERVER} GROUP BY distinct_id), \
         s AS (SELECT person, COALESCE(signed_up, first_seen) AS signup FROM persons){signed_in}, \
         p AS (SELECT CASE WHEN t.distinct_id IS NOT NULL THEN coalesce(t.v, '(none)') END AS g, {named}, \
           CASE WHEN {known} THEN 1 ELSE 0 END AS known, \
           CASE WHEN is_user(u.distinct_id){or_signed_in} THEN 0 ELSE {times} END AS visits, \
           CASE WHEN starts_with(u.distinct_id, 'ck_') \
             AND NOT is_user(u.distinct_id){and_signed_out} THEN 1 ELSE 0 END AS daily, \
           CASE WHEN {known} AND s.signup >= {start} THEN 1 ELSE 0 END AS signed, \
           u.ok, CASE WHEN u.days >= 2 THEN 1 ELSE 0 END AS back, \
           CASE WHEN {known} AND u.first_ts < now() - INTERVAL '{churn} days' THEN 1 ELSE 0 END AS judged, \
           CASE WHEN {known} AND u.first_ts < now() - INTERVAL '{churn} days' \
             AND u.last_ts < now() - INTERVAL '{churn} days' THEN 1 ELSE 0 END AS churned \
           FROM u LEFT JOIN t ON t.distinct_id = u.distinct_id \
           LEFT JOIN s ON s.person = u.distinct_id{join}), \
         n AS (SELECT g, kind, name, sum(known) AS known, sum(visits) AS visits, sum(daily) AS daily, sum(signed) AS signed, \
           sum(known * ok) AS reached, sum(known * back) AS returned, \
           sum(judged) AS judged, sum(churned) AS churned, \
           sum(signed * ok) AS new_reached, sum(signed * back) AS new_returned FROM p GROUP BY g, kind, name), \
         r AS (SELECT g, kind, name, known AS name_users, visits AS name_visitors, \
           row_number() OVER (PARTITION BY g ORDER BY CASE WHEN name IS NULL THEN 1 ELSE 0 END, \
             known + visits DESC, name, kind) AS rk, \
           sum(known) OVER (PARTITION BY g) AS users, sum(visits) OVER (PARTITION BY g) AS visitors, \
           sum(signed) OVER (PARTITION BY g) AS signed_up, sum(reached) OVER (PARTITION BY g) AS reached, \
           sum(returned) OVER (PARTITION BY g) AS returned, sum(judged) OVER (PARTITION BY g) AS judged, \
           sum(churned) OVER (PARTITION BY g) AS churned, \
           sum(visits) OVER () AS all_visitors, sum(daily) OVER () AS all_daily, sum(signed) OVER () AS all_signed_up, \
           sum(new_reached) OVER () AS all_reached, sum(new_returned) OVER () AS all_returned FROM n) \
         SELECT * FROM r WHERE rk <= {NAMES} \
         ORDER BY CASE WHEN g IS NULL THEN 0 ELSE 1 END, users + visitors DESC, g, rk{limit}"
    );
    let (span, all) = (Span::days(90), daily.of_all());
    let found = q.sql(project, &sql).await?.rows;
    let mut report = AcquisitionReport::default();
    if let Some(r) = found.first() {
        let (visitor_days, accounts) = (int(r, "all_visitors"), int(r, "all_signed_up"));
        report.steps = AcquisitionSteps {
            visitors: span.mean(all, visitor_days),
            accounts,
            signup_rate: signup_rate(visitor_days, accounts),
            first_success: int(r, "all_reached"),
            came_back: int(r, "all_returned"),
            accounts_without_landing: 0,
            cookieless: int(r, "all_daily") * 2 > visitor_days,
        };
    }
    let out = &mut report.rows;
    for r in &found {
        let (visitor_days, signed_up) = (int(r, "visitors"), int(r, "signed_up"));
        let Some(value) = text(r, "g") else {
            report.steps.accounts_without_landing = signed_up;
            continue;
        };
        // The rows of a group follow each other, one per name.
        if out.last().is_none_or(|l| l.value != value) {
            let (users, visitors) = (int(r, "users"), span.mean(all, visitor_days));
            out.push(AcquisitionRow {
                value,
                users,
                visitors,
                visitor_days,
                visitors_average: all.on().then(|| span.average(all, visitor_days)),
                signed_up,
                signup_rate: signup_rate(visitor_days, signed_up),
                reached: int(r, "reached"),
                returned: int(r, "returned"),
                judged: int(r, "judged"),
                churned: int(r, "churned"),
                names: Vec::new(),
                others: if key == "acq_channel" {
                    users + visitors
                } else {
                    0
                },
            });
        }
        let people = int(r, "name_users") + span.mean(all, int(r, "name_visitors"));
        if let (Some(kind), Some(name), Some(row)) =
            (text(r, "kind"), text(r, "name"), out.last_mut())
            && people >= MIN_USERS
        {
            row.others = (row.others - people).max(0);
            row.names.push(AcquisitionName { kind, name, people });
        }
    }
    if by == "page" {
        report.more_pages = out.len() > MAX_PAGES;
        out.truncate(MAX_PAGES);
    }
    out.sort_by(|a, b| {
        b.value_rate()
            .total_cmp(&a.value_rate())
            .then(b.users.cmp(&a.users))
            .then(a.value.cmp(&b.value))
    });
    Ok(report)
}
