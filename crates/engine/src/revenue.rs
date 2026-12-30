//! Revenue on success events (#231). When a feature's success event
//! carries `revenue` (or `value`) and optionally `currency`, the board
//! shows revenue per feature, role and release, and per active user.
//! Other events' amounts are ignored. Without a rate table in the feature
//! map, each currency stays on its own (never summed).

use std::collections::BTreeMap;

use openlens_featuremap::FeatureMap;
use openlens_query::QueryEngine;
use serde::Serialize;

use crate::keylist::among;
use crate::population::FOLLOWED;
use crate::whole::{ASK, cut};
use crate::{Filters, Result, board_people, int, lit, lookups, source, text};

/// Revenue figures in one currency.
#[derive(Debug, Clone, Default, Serialize, PartialEq)]
pub struct Money {
    /// ISO code (`EUR`), or `?` when events gave none and no display
    /// currency is set.
    pub currency: String,
    /// Total.
    pub total: f64,
    /// Success events with an amount.
    pub orders: i64,
    /// Users who paid. With anonymous users, those measured in detail
    /// (D-322).
    pub payers: i64,
    /// Total per active user of the window. With anonymous users, what those
    /// measured in detail paid, over how many of them were active.
    pub per_active_user: f64,
}

/// Revenue of the last 30 days.
#[derive(Debug, Clone, Default, Serialize)]
pub struct Revenue {
    /// Totals, one per currency (one only when a display currency is set).
    pub totals: Vec<Money>,
    /// (feature, currency, total), largest first.
    pub by_feature: Vec<(String, String, f64)>,
    /// (role, currency, total).
    pub by_role: Vec<(String, String, f64)>,
    /// (release, currency, total).
    pub by_release: Vec<(String, String, f64)>,
    /// Whether amounts were converted into the display currency.
    pub converted: bool,
    /// Some roles or releases are left out of `by_role` and `by_release`:
    /// more of them than one read returns (#1184). The totals and the
    /// features count every payment.
    pub partial: bool,
    /// When the first of these payments was made (milliseconds since the
    /// Unix epoch): the store keeps the project's first (#1356).
    #[serde(skip)]
    pub first_at: Option<i64>,
}

/// An event's amount: its `revenue` property, else its `value` (#231).
/// The lifecycle's paid stage reads the same (#708).
pub(crate) const AMOUNT: &str = "coalesce(CAST(regexp_match(properties, '\"revenue\":(-?[0-9]+(\\.[0-9]+)?)')[1] AS DOUBLE), \
     CAST(regexp_match(properties, '\"value\":(-?[0-9]+(\\.[0-9]+)?)')[1] AS DOUBLE))";

/// An event's currency: its `currency` property, upper-cased (#231).
pub(crate) const CURRENCY: &str =
    "upper(regexp_match(properties, '\"currency\":\"([A-Za-z]{3})\"')[1])";

/// An amount in the currency it is shown in: the display currency when
/// the map sets one and it converts (same currency, or a rate), else its
/// own (`?` when the event gave none and no display currency is set).
pub(crate) fn shown(
    settings: Option<&openlens_featuremap::RevenueSettings>,
    cur: Option<String>,
    amt: f64,
) -> (String, f64) {
    match settings {
        Some(s) => {
            let c = cur.unwrap_or_else(|| s.currency.clone());
            if c == s.currency {
                (c, amt)
            } else if let Some(rate) = s.rates.get(&c) {
                (s.currency.clone(), amt * rate)
            } else {
                (c, amt)
            }
        }
        None => (cur.unwrap_or_else(|| "?".into()), amt),
    }
}

/// The currency an amount in `cur` is shown in, in SQL: [`shown`]'s rule.
fn shown_sql(settings: Option<&openlens_featuremap::RevenueSettings>, cur: &str) -> Result<String> {
    let Some(s) = settings else {
        return Ok(format!("coalesce({cur}, '?')"));
    };
    let into = lit(&s.currency)?;
    let list = s
        .rates
        .keys()
        .chain([&s.currency])
        .map(|c| lit(c))
        .collect::<Result<Vec<_>>>()?
        .join(", ");
    Ok(format!(
        "CASE WHEN {cur} IS NULL OR {cur} IN ({list}) THEN {into} ELSE {cur} END"
    ))
}

/// The people active in the last 30 days. A closed day comes from its
/// `person_day` rows, rolled up with any map: they keep the role as it was
/// sent, and the features play no part.
async fn active_people(
    q: &QueryEngine,
    project: &str,
    m: &FeatureMap,
    f: &Filters,
    src: &str,
) -> Result<i64> {
    let now = chrono::Utc::now();
    let people = board_people::People {
        src,
        role: lookups(m).0,
        task: "false",
        rolled: crate::releases::rolled_days(q, project, now).await?,
        now,
    };
    let sql = format!(
        "SELECT count(DISTINCT distinct_id) AS n FROM {} WHERE {FOLLOWED}",
        people.rows(f, 30)?
    );
    let rows = q.sql(project, &sql).await?.rows;
    Ok(rows.first().map_or(0, |r| int(r, "n")))
}

/// Revenue of a project, or None when no success event carries an amount.
pub async fn revenue(
    q: &QueryEngine,
    project: &str,
    map: Option<&FeatureMap>,
    f: &Filters,
) -> Result<Option<Revenue>> {
    let q = &q.with_params(&f.params()?);
    let Some(m) = map else { return Ok(None) };
    let successes: Vec<(String, String)> = m
        .features
        .iter()
        .filter_map(|x| x.success.clone().map(|s| (x.key.clone(), s)))
        .collect();
    if successes.is_empty() {
        return Ok(None);
    }
    let src = source(map);
    let w = f.clause(30)?;
    let success = among("event", successes.iter().map(|(_, s)| s.as_str()))?;
    let amount = AMOUNT;
    let cur = CURRENCY;
    let settings = m.revenue.as_ref();
    // Added up in SQL (#1184): the rows follow the features, roles, releases
    // and currencies, not the payments. An amount too large to be a number
    // is no payment.
    let paid = format!(
        "(SELECT * FROM (SELECT event, coalesce(role, '(none)') AS role, \
          coalesce(release, '(none)') AS release, distinct_id, timestamp, {cur} AS cur, {amount} AS amt \
          FROM {src} WHERE {w} AND {success}) r \
          WHERE amt BETWEEN -1.7976931348623157e308 AND 1.7976931348623157e308) AS paid"
    );
    // The features' rows first: they hold every payment once.
    let sql = format!(
        "SELECT cur, event, role, release, sum(amt) AS amt, count(*) AS orders, \
         date_part('epoch', min(CASE WHEN amt > 0 THEN timestamp END)) AS paid_first FROM {paid} \
         GROUP BY GROUPING SETS ((cur, event), (cur, role), (cur, release)) \
         ORDER BY event IS NULL, orders DESC, role, release, cur LIMIT {ASK}"
    );
    let only = if q.daily(project).await?.on() {
        format!(" WHERE {FOLLOWED}")
    } else {
        String::new()
    };
    let payers_sql = format!(
        "SELECT shown, count(DISTINCT distinct_id) AS n FROM \
         (SELECT distinct_id, {shown} AS shown FROM {paid}{only}) s GROUP BY shown",
        shown = shown_sql(settings, "cur")?,
    );
    // What the people measured in detail paid: the rest has no person.
    let own_sql = (!only.is_empty())
        .then(|| format!("SELECT cur, sum(amt) AS amt FROM {paid}{only} GROUP BY cur LIMIT {ASK}"));
    let own = async {
        match &own_sql {
            Some(sql) => q.sql(project, sql).await.map(Some),
            None => Ok(None),
        }
    };
    // The people are read once there is a payment: most apps have none.
    let rows = q.sql(project, &sql).await?;
    let partial = cut(&rows);
    let rows = rows.rows;
    if rows.is_empty() {
        return Ok(None);
    }
    let (payers, active, own) = futures::join!(
        q.sql(project, &payers_sql),
        active_people(q, project, m, f, &src),
        own
    );
    let payers: BTreeMap<String, i64> = payers?
        .rows
        .iter()
        .filter_map(|r| Some((text(r, "shown")?, int(r, "n"))))
        .collect();
    let active = active?.max(1);
    let own: Option<BTreeMap<String, f64>> = own?.map(|r| {
        let mut by: BTreeMap<String, f64> = BTreeMap::new();
        for r in &r.rows {
            if let Some(amt) = r.get("amt").and_then(serde_json::Value::as_f64) {
                let (c, v) = shown(settings, text(r, "cur"), amt);
                *by.entry(c).or_default() += v;
            }
        }
        by
    });
    let feature_of = |event: &str| -> String {
        successes
            .iter()
            .find(|(_, s)| s == event)
            .map_or_else(|| event.to_owned(), |(k, _)| k.clone())
    };
    let mut totals: BTreeMap<String, (f64, i64)> = BTreeMap::new();
    let mut by_f: BTreeMap<(String, String), f64> = BTreeMap::new();
    let mut by_r: BTreeMap<(String, String), f64> = BTreeMap::new();
    let mut by_rel: BTreeMap<(String, String), f64> = BTreeMap::new();
    let mut converted = false;
    let first_at = rows
        .iter()
        .filter_map(|r| r.get("paid_first").and_then(serde_json::Value::as_f64))
        .min_by(f64::total_cmp)
        .map(|s| (s * 1_000.0).round() as i64);
    for r in &rows {
        let Some(amt) = r.get("amt").and_then(serde_json::Value::as_f64) else {
            continue;
        };
        let raw_cur = text(r, "cur");
        let (c, v) = shown(settings, raw_cur.clone(), amt);
        if raw_cur.is_some_and(|rc| rc != c) {
            converted = true;
        }
        // One of the three is set: the grouping the row belongs to.
        if let Some(event) = text(r, "event") {
            let t = totals.entry(c.clone()).or_default();
            t.0 += v;
            t.1 += int(r, "orders");
            *by_f.entry((feature_of(&event), c)).or_default() += v;
        } else if let Some(role) = text(r, "role") {
            *by_r.entry((role, c)).or_default() += v;
        } else if let Some(release) = text(r, "release") {
            *by_rel.entry((release, c)).or_default() += v;
        }
    }
    let flat = |m: BTreeMap<(String, String), f64>| {
        let mut v: Vec<(String, String, f64)> =
            m.into_iter().map(|((a, b), x)| (a, b, x)).collect();
        v.sort_by(|a, b| b.2.total_cmp(&a.2).then(a.0.cmp(&b.0)));
        v.truncate(20);
        v
    };
    let mut t: Vec<Money> = totals
        .into_iter()
        .map(|(currency, (total, orders))| Money {
            payers: payers.get(&currency).copied().unwrap_or(0),
            per_active_user: own
                .as_ref()
                .map_or(total, |o| o.get(&currency).copied().unwrap_or(0.0))
                / active as f64,
            currency,
            total,
            orders,
        })
        .collect();
    t.sort_by(|a, b| b.total.total_cmp(&a.total));
    Ok(Some(Revenue {
        totals: t,
        by_feature: flat(by_f),
        by_role: flat(by_r),
        by_release: flat(by_rel),
        converted,
        partial,
        first_at,
    }))
}

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used)]
    use super::*;
    use crate::whole::tests::{engine, event};

    /// Payments past the engine's rows are added up, each payer once per
    /// currency shown (#1184).
    #[tokio::test]
    async fn every_payment_counts_past_the_row_limit() {
        let all: Vec<_> = (0..12)
            .map(|i| {
                // Three people pay four times each, half of it in dollars.
                let mut e = event(&format!("u{}", i % 3), &format!("s{i}"), "paid");
                let cur = if i % 2 == 0 { "EUR" } else { "USD" };
                e.properties = format!("{{\"revenue\":10,\"currency\":\"{cur}\"}}");
                e.role = Some("admin".into());
                e
            })
            .collect();
        let map = |more: &str| {
            let base = "features:\n  - key: pay\n    name: Pay\n    success: paid\n    entry: { routes: ['/pay'] }\n";
            openlens_featuremap::parse(&format!("{more}{base}"))
                .map
                .unwrap()
        };
        let (_dir, q) = engine(&all, 6);
        let f = Filters::default();
        let own = revenue(&q, "p", Some(&map("")), &f).await.unwrap().unwrap();
        let each: Vec<_> = own.totals.iter().map(|t| (t.orders, t.payers)).collect();
        assert_eq!(each, [(6, 3), (6, 3)], "{own:?}");
        let one = map("revenue: { currency: EUR, rates: { USD: 0.5 } }\n");
        let one = revenue(&q, "p", Some(&one), &f).await.unwrap().unwrap();
        assert!(one.converted && !one.partial, "{one:?}");
        let t = &one.totals[0];
        assert_eq!((one.totals.len(), t.orders, t.payers), (1, 12, 3));
        assert!((t.total - 90.0).abs() < 1e-9, "{one:?}");
        for by in [&one.by_feature, &one.by_role, &one.by_release] {
            assert!((by[0].2 - t.total).abs() < 1e-9, "{one:?}");
        }
        let first = all.iter().map(|e| e.timestamp.timestamp_millis()).min();
        let gap = one.first_at.unwrap() - first.unwrap();
        assert!(gap.abs() <= 1, "{one:?}");
    }
}
