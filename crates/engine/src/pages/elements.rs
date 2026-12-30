//! What is clicked on one page, by how many people and where, and how far
//! they read it (#1438).

use openlens_query::QueryEngine;
use serde::Serialize;
use serde_json::{Map, Value};

use super::{DESKTOP_FROM, TABLET_FROM};
use super::{Hotspot, RAGE, TAG, VW, Viewport, hotspot, label, only};
use crate::population::visitors_over;
use crate::{Filters, PagePeriod, Result, SAMPLE_WEIGHT, float, int, text};

/// The most clicked elements a page's answer lists.
pub const PAGE_ELEMENTS: usize = 20;
/// Elements read, to find where the clicks without effect were.
const READ: usize = 200;

/// Where an element is clicked: the middle of its clicks.
#[derive(Debug, Clone, Copy, PartialEq, Serialize)]
pub struct At {
    /// From the left, as a share of the viewport's width.
    pub x: f64,
    /// From the top of the page, in pixels.
    pub y: i64,
}

/// A clicked element of a page.
#[derive(Debug, Clone, Serialize)]
pub struct Element {
    /// Its label, feature, clicks and rage clicks.
    #[serde(flatten)]
    pub spot: Hotspot,
    /// Everybody who clicked it, users or not. With anonymous users, those
    /// of an average day (D-322).
    pub people: i64,
    /// Its tag (`button`), when it was sent.
    pub tag: Option<String>,
    /// Where it is; none when no click has a position.
    pub at: Option<At>,
}

/// Clicks of one viewport class on a page.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct ViewportClicks {
    /// `mobile`, `tablet`, `desktop`, or `unknown` for clicks without a
    /// viewport width (from the keyboard, or an older SDK).
    pub viewport: String,
    /// Clicks.
    pub clicks: i64,
}

/// What is clicked on `path` over `period`: the most clicked elements (by the
/// feature their element names, else author label, text or tag; with
/// `viewport`, only the clicks of that class), at most 200, and every click of
/// the page per viewport class.
///
/// # Errors
/// A failed query, or a filter that is not acceptable.
pub async fn page_elements(
    q: &QueryEngine,
    project: &str,
    src: &str,
    (f, period): (&Filters, &PagePeriod),
    path: &str,
    viewport: Option<Viewport>,
) -> Result<(Vec<Element>, Vec<ViewportClicks>)> {
    let mut params = f.params()?;
    let w = period.clause(f)?;
    let p = crate::bind(&mut params, path)?;
    let q = &q.with_params(&params);
    let vf = only(viewport, "vw");
    let label = label(src);
    let base = format!(
        "SELECT {label} AS label, feature AS feat, {RAGE} AS rage, {VW} AS vw, {TAG} AS tag, \
                CAST(regexp_match(properties, '\"\\$x\":([0-9.]+)')[1] AS DOUBLE) AS x, \
                CAST(regexp_match(properties, '\"\\$y\":([0-9]+)')[1] AS DOUBLE) AS y, \
                distinct_id, timestamp \
         FROM {src} WHERE {w} AND event = '$click' AND path = {p}"
    );
    // The positions the click map draws, and no other.
    let drawn = |of: &str| {
        format!(
            "approx_median(CASE WHEN x IS NOT NULL AND y IS NOT NULL AND x <= 1 AND y < 30000 THEN {of} END)"
        )
    };
    let elements_sql = format!(
        "SELECT label, feat, count(*) AS clicks, sum(rage) AS rage, {people} AS people, \
                max(tag) AS tag, {x} AS x, {y} AS y FROM ({base}) c \
         WHERE true{vf} GROUP BY label, feat ORDER BY clicks DESC, label LIMIT {READ}",
        people = visitors_over("timestamp", period.span()),
        x = drawn("x"),
        y = drawn("y"),
    );
    let classes_sql = format!(
        "SELECT CASE WHEN vw IS NULL THEN 'unknown' WHEN vw < {TABLET_FROM} THEN 'mobile' \
                WHEN vw < {DESKTOP_FROM} THEN 'tablet' ELSE 'desktop' END AS v, count(*) AS n \
         FROM ({base}) c GROUP BY 1"
    );
    let (elements, classes) =
        futures::join!(q.sql(project, &elements_sql), q.sql(project, &classes_sql));
    let elements = elements?.rows.iter().map(element).collect();
    let classes = classes?.rows;
    // Every class in a fixed order, the empty ones too: an agent reads
    // "no mobile click" rather than a missing line.
    let per_class = Viewport::ALL
        .iter()
        .map(|v| v.as_str())
        .chain(["unknown"])
        .map(|name| ViewportClicks {
            viewport: name.to_owned(),
            clicks: classes
                .iter()
                .find(|r| text(r, "v").as_deref() == Some(name))
                .map_or(0, |r| int(r, "n")),
        })
        .collect();
    Ok((elements, per_class))
}

fn element(r: &Map<String, Value>) -> Element {
    let place = |k: &str| r.get(k).and_then(Value::as_f64);
    Element {
        spot: hotspot(r),
        people: int(r, "people"),
        tag: text(r, "tag"),
        at: place("x")
            .zip(place("y"))
            .map(|(x, y)| At { x, y: y as i64 }),
    }
}

/// Who viewed a page, and how far down the visits went.
#[derive(Debug, Clone, Default, PartialEq, Serialize)]
pub struct Reached {
    /// Everybody who viewed it, users or not. With anonymous users, those of
    /// an average day (D-322).
    pub people: i64,
    /// The visits whose scroll was measured, what `tenths` is a share of:
    /// scaled up when only a sample of the sessions sends it.
    pub visits: i64,
    /// The share of these visits that reached each tenth of the page: 10%,
    /// 20%, up to its end. Empty without a visit measured.
    pub tenths: Vec<f64>,
}

/// Who viewed `path` over `period`, and how far they went, on every device: a
/// scroll carries no viewport width.
///
/// The daily table of the scrolls does not know who scrolled, so it cannot
/// leave the team out: this reads the `$scroll` events of the page.
///
/// # Errors
/// A failed query, or a filter that is not acceptable.
pub async fn page_reached(
    q: &QueryEngine,
    project: &str,
    src: &str,
    (f, period): (&Filters, &PagePeriod),
    path: &str,
) -> Result<Reached> {
    let mut params = f.params()?;
    let w = period.clause(f)?;
    let p = crate::bind(&mut params, path)?;
    let q = &q.with_params(&params);
    let people_sql = format!(
        "SELECT {} AS n FROM {src} WHERE {w} AND event = '$pageview' AND path = {p}",
        visitors_over("timestamp", period.span())
    );
    let scroll_sql = format!(
        "SELECT CAST(least(floor(d / 10), 10) AS BIGINT) AS tenth, sum(w) AS n FROM ( \
           SELECT session_id, max({SAMPLE_WEIGHT}) AS w, \
                  max(CAST(regexp_match(properties, '\"\\$depth\":([0-9]+)')[1] AS DOUBLE)) AS d \
           FROM {src} WHERE {w} AND event = '$scroll' AND path = {p} GROUP BY session_id) s \
         WHERE d IS NOT NULL GROUP BY 1"
    );
    let (people, scroll) =
        futures::try_join!(q.sql(project, &people_sql), q.sql(project, &scroll_sql))?;
    let deepest: Vec<(i64, f64)> = scroll
        .rows
        .iter()
        .map(|r| (int(r, "tenth"), float(r, "n")))
        .collect();
    let (visits, tenths) = tenths(&deepest);
    Ok(Reached {
        people: people.rows.first().map_or(0, |r| int(r, "n")),
        visits,
        tenths,
    })
}

/// The visits of `deepest` (the last tenth they reached, and how many), and
/// the share of them that reached each tenth, from the first to the tenth.
fn tenths(deepest: &[(i64, f64)]) -> (i64, Vec<f64>) {
    let from = |tenth: i64| -> f64 {
        let there = deepest.iter().filter(|(d, _)| *d >= tenth);
        there.map(|(_, n)| n).sum()
    };
    let all = from(0);
    if all <= 0.0 {
        return (0, Vec::new());
    }
    let shares = (1..=10).map(|t| from(t) / all).collect();
    (all.round() as i64, shares)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn who_reached_a_tenth_reached_those_above_it() {
        let (visits, shares) = tenths(&[(10, 3.0), (0, 1.0), (4, 5.0), (7, 1.0)]);
        assert_eq!((visits, shares.len()), (10, 10));
        assert!(shares.windows(2).all(|w| w[0] >= w[1]), "{shares:?}");
        // The visit that stopped above the first tenth is in none.
        assert!((shares[0] - 0.9).abs() < 1e-9, "{shares:?}");
        assert!((shares[9] - 0.3).abs() < 1e-9, "{shares:?}");
        assert_eq!(tenths(&[]), (0, Vec::new()));
    }
}
