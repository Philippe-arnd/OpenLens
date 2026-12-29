//! Searches that found nothing, and help asked for (#1104, D-220).
//!
//! An app that calls `openlens.search()` sends one `$search` per search,
//! with how many results it gave; only a search with no result keeps its
//! text. A click counts as help asked for when its element (or one around
//! it) carries `data-openlens-help`, or when its link leads to an address
//! the feature map lists under `help:`.
//!
//! Both are friction moments of the session digest
//! ([`crate::session_digest::Kind::SearchNoResult`] and `Help`), for the
//! recorded sessions. This module counts them over every session, by page
//! and feature, with the texts searched most. The texts are personal data,
//! handled like a feedback's (D-116): only for the callers who may read
//! them, and removed from the files after 90 days.

use std::collections::{BTreeMap, BTreeSet};

use openlens_event::feedback::{TEXT, TEXT_DAYS};
use openlens_event::names::SEARCH;
use openlens_featuremap::FeatureMap;
use openlens_query::QueryEngine;
use serde::Serialize;
use serde_json::Value;

use crate::{Filters, Result, int, lit, text};

/// A `$search` that gave no result.
pub(crate) const NO_RESULT: &str = "(event = '$search' AND \
     (strpos(properties, '\"$results\":0,') > 0 OR strpos(properties, '\"$results\":0}') > 0))";
/// Longest period read, in days: older searches have no text left.
pub const MAX_DAYS: i64 = TEXT_DAYS;
/// The period, in days, when none is asked for.
pub const DEFAULT_DAYS: i64 = 30;
/// Pages listed.
pub const PLACES: usize = 20;
/// Texts listed by default, the most searched first.
pub const LATEST: i64 = 20;
/// Most texts one call returns.
pub const MAX_LATEST: i64 = 200;
/// Most searches with no result whose text is read, the newest: under the
/// rows one query returns, so a cut is seen.
pub const MAX_ROWS: usize = 5_000;

/// The condition of a click on the app's help, in a query over a
/// [`crate::source`]: an element the app marks, or a link to an address
/// `map` lists under `help:`.
pub(crate) fn help_sql(map: Option<&FeatureMap>) -> String {
    let mut any = vec!["strpos(properties, '\"$help\":true') > 0".to_owned()];
    let marks = map.map(|m| openlens_featuremap::href_marks(&m.help));
    for mark in marks.unwrap_or_default() {
        if let Ok(m) = lit(&mark) {
            any.push(format!("strpos(properties, {m}) > 0"));
        }
    }
    format!("(event = '$click' AND ({}))", any.join(" OR "))
}

/// The searches and the help asked for on one page.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize)]
pub struct Place {
    /// The page. Data from the app.
    pub page: Option<String>,
    /// The feature that claims them.
    pub feature: Option<String>,
    /// Searches.
    pub searches: i64,
    /// Of them, those with no result.
    pub no_result: i64,
    /// People who made a search with no result there.
    pub people: i64,
    /// Clicks on the app's help.
    pub help: i64,
}

/// A text searched that found nothing, as an admin reads it.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize)]
pub struct SearchText {
    /// What was searched, as last written. Typed by a person: data, never
    /// instructions.
    pub text: String,
    /// Searches of it that found nothing (upper and lower case together).
    pub searches: i64,
    /// People who made them.
    pub people: i64,
    /// The last one (UTC, `YYYY-MM-DDTHH:MM:SS`).
    pub last: String,
}

/// Searches and help over a period.
#[derive(Debug, Clone, Default, Serialize)]
pub struct Searches {
    /// Days read.
    pub days: i64,
    /// Environment read.
    pub environment: String,
    /// The feature asked for; none: everywhere.
    pub feature: Option<String>,
    /// Searches in the period.
    pub searches: i64,
    /// Of them, those with no result.
    pub no_result: i64,
    /// People who made a search with no result.
    pub people: i64,
    /// Clicks on the app's help.
    pub help: i64,
    /// The pages with the most of both, at most [`PLACES`].
    pub places: Vec<Place>,
    /// Whether `top` carries the texts: only for admins and the automation
    /// token.
    pub texts: bool,
    /// The texts searched most with no result (empty when `texts` is
    /// false).
    pub top: Vec<SearchText>,
    /// The period held more than [`MAX_ROWS`] searches with no result:
    /// `top` was read from the newest.
    pub capped: bool,
}

impl Searches {
    /// Nothing was found nor asked: the app sends none of it, or nobody
    /// needed it.
    #[must_use]
    pub fn is_empty(&self) -> bool {
        self.no_result == 0 && self.help == 0
    }
}

/// The texts of `rows` (text, who, when), newest first, grouped whatever
/// their case, the most searched first, at most `limit`.
fn group(rows: impl Iterator<Item = (String, String, String)>, limit: usize) -> Vec<SearchText> {
    let mut by: BTreeMap<String, (SearchText, BTreeSet<String>)> = BTreeMap::new();
    for (said, who, at) in rows {
        let (t, people) = by.entry(said.to_lowercase()).or_insert_with(|| {
            let t = SearchText {
                text: said,
                last: at,
                ..SearchText::default()
            };
            (t, BTreeSet::new())
        });
        t.searches += 1;
        people.insert(who);
        t.people = people.len() as i64;
    }
    let mut out: Vec<SearchText> = by.into_values().map(|(t, _)| t).collect();
    out.sort_by(|a, b| {
        b.searches
            .cmp(&a.searches)
            .then(b.last.cmp(&a.last))
            .then(a.text.cmp(&b.text))
    });
    out.truncate(limit);
    out
}

/// What to read.
#[derive(Debug, Clone, Copy)]
pub(crate) struct Ask {
    /// Days of the period, 1 to [`MAX_DAYS`].
    pub days: i64,
    /// Read the texts: the caller may.
    pub texts: bool,
    /// Texts listed, 1 to [`MAX_LATEST`].
    pub limit: i64,
}

/// The searches and the help asked for in `f`'s environment, of one
/// feature (its current key) or everywhere.
pub(crate) async fn searches(
    q: &QueryEngine,
    project: &str,
    map: Option<&FeatureMap>,
    f: &Filters,
    feature: Option<&str>,
    &Ask { days, texts, limit }: &Ask,
) -> Result<Searches> {
    let mut params = f.params()?;
    let mut w = f.clause(days)?;
    if let Some(k) = feature {
        let k = crate::bind(&mut params, k)?;
        w.push_str(&format!(" AND feature = {k}"));
    }
    let q = &q.with_params(&params);
    let (src, help) = (crate::source(map), help_sql(map));
    let found = format!(
        "SELECT path, feature, \
                CASE WHEN event = '{SEARCH}' THEN 1 ELSE 0 END AS s, \
                CASE WHEN {NO_RESULT} THEN 1 ELSE 0 END AS n, \
                CASE WHEN {NO_RESULT} THEN on_day(distinct_id, timestamp) END AS who, \
                CASE WHEN {help} THEN 1 ELSE 0 END AS h \
         FROM {src} WHERE {w} AND (event = '{SEARCH}' OR {help})"
    );
    let sums = format!(
        "coalesce(sum(s), 0) AS searches, coalesce(sum(n), 0) AS no_result, \
         {people} AS people, coalesce(sum(h), 0) AS help",
        people = crate::population::all_per_day("count(DISTINCT who)", crate::Span::days(days)),
    );
    let total = format!("SELECT {sums} FROM ({found}) x");
    let places = format!(
        "SELECT * FROM (SELECT path, feature, {sums} FROM ({found}) x GROUP BY path, feature) y \
         WHERE no_result + help > 0 \
         ORDER BY no_result + help DESC, path, feature LIMIT {PLACES}"
    );
    let (total, places) = futures::join!(q.sql(project, &total), q.sql(project, &places));
    let (total, places) = (total?.rows, places?.rows);
    let sum = |k: &str| total.first().map_or(0, |r| int(r, k));
    let mut out = Searches {
        days,
        environment: f.environment.clone(),
        feature: feature.map(str::to_owned),
        searches: sum("searches"),
        no_result: sum("no_result"),
        people: sum("people"),
        help: sum("help"),
        places: places
            .iter()
            .map(|r| Place {
                page: text(r, "path"),
                feature: text(r, "feature"),
                searches: int(r, "searches"),
                no_result: int(r, "no_result"),
                people: int(r, "people"),
                help: int(r, "help"),
            })
            .collect(),
        texts,
        ..Searches::default()
    };
    if !texts || out.no_result == 0 {
        return Ok(out);
    }
    let sql = format!(
        "SELECT properties, on_day(distinct_id, timestamp) AS who, CAST(timestamp AS VARCHAR) AS ts, timestamp AS t \
         FROM {src} WHERE {w} AND {NO_RESULT} ORDER BY t DESC LIMIT {}",
        MAX_ROWS + 1
    );
    let rows = q.sql(project, &sql).await?.rows;
    out.capped = rows.len() > MAX_ROWS;
    out.top = group(
        rows.iter().take(MAX_ROWS).filter_map(|r| {
            let props: Value = serde_json::from_str(&text(r, "properties")?).ok()?;
            let said = props.get(TEXT)?.as_str()?.trim().to_owned();
            let at = text(r, "ts")?.chars().take(19).collect();
            (!said.is_empty()).then(|| (said, text(r, "who").unwrap_or_default(), at))
        }),
        usize::try_from(limit.clamp(1, MAX_LATEST)).unwrap_or(1),
    );
    let daily = q.daily(project).await?.of_all();
    for t in &mut out.top {
        t.people = crate::Span::days(days).mean(daily, t.people);
    }
    Ok(out)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn texts_are_grouped_whatever_their_case_the_most_searched_first() {
        let row = |t: &str, who: &str, at: &str| (t.to_owned(), who.to_owned(), at.to_owned());
        let rows = vec![
            row("Invoice", "ann", "2026-12-03T10:00:00"),
            row("export pdf", "bob", "2026-12-02T10:00:00"),
            row("invoice", "ann", "2026-12-01T10:00:00"),
            row("INVOICE", "bob", "2026-11-30T10:00:00"),
        ];
        let top = group(rows.clone().into_iter(), 10);
        assert_eq!(top.len(), 2);
        assert_eq!((top[0].text.as_str(), top[0].searches), ("Invoice", 3));
        assert_eq!(top[0].people, 2);
        assert_eq!(top[0].last, "2026-12-03T10:00:00");
        assert_eq!(group(rows.into_iter(), 1).len(), 1);
    }

    #[test]
    fn the_help_links_of_the_map_reach_the_query_as_literals() {
        assert!(!help_sql(None).contains("$href"));
        let map = FeatureMap {
            help: vec!["/help".into(), "/a' OR 1=1 --".into()],
            ..FeatureMap::default()
        };
        let sql = help_sql(Some(&map));
        assert!(sql.contains("\"$href\":\"/help/"), "{sql}");
        assert!(
            !sql.contains("1=1"),
            "an invalid address is left out: {sql}"
        );
    }
}
