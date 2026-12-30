//! Per-page hotspots: views, how far people scroll, what they click and
//! where they rage-click (30 days unless asked). A lean heatmap: no screenshots,
//! computed from events the SDK already sends. Read through the commands
//! `pages.list` and `pages.click_map` (#961), which the Pages and Heatmap
//! tabs, the REST API, the CLI and the MCP `pages` tool share.

use serde::{Deserialize, Serialize};
use serde_json::{Map, Value};

use crate::{Filters, Result, float, int, text, unescaped};
use openlens_event::daily_id;
use openlens_query::QueryEngine;

/// The device class of a click, from the viewport width the SDK sends
/// with it (`$vw`, #961). Fixed thresholds (D-014): `mobile` below 768 px,
/// `tablet` from 768 to 1023 px, `desktop` from 1024 px. A heatmap mixing
/// them misleads: layouts reflow with the width.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Viewport {
    /// Below [`TABLET_FROM`] pixels.
    Mobile,
    /// From [`TABLET_FROM`] to below [`DESKTOP_FROM`] pixels.
    Tablet,
    /// From [`DESKTOP_FROM`] pixels.
    Desktop,
}

/// The narrowest tablet viewport, in pixels.
pub const TABLET_FROM: i64 = 768;
/// The narrowest desktop viewport, in pixels.
pub const DESKTOP_FROM: i64 = 1024;

/// The viewport width of a `$click`, in pixels (`NULL` without one: a
/// click from the keyboard, or an SDK older than heatmaps).
const VW: &str = "CAST(regexp_match(properties, '\"\\$vw\":([0-9]+)')[1] AS DOUBLE)";

/// A click's author label (`$label`: the `aria-label` or `title` the
/// app's authors gave it, #988).
pub(crate) const AUTHOR_LABEL: &str =
    "regexp_match(properties, '\"\\$label\":\"([^\"]{1,60})\"')[1]";
/// A click's visible text (`$text`).
pub(crate) const TEXT: &str = "regexp_match(properties, '\"\\$text\":\"([^\"]{1,60})\"')[1]";
/// A click's tag (`$tag`).
pub(crate) const TAG: &str = "regexp_match(properties, '\"\\$tag\":\"([a-z0-9-]+)\"')[1]";

/// What a click is called, in a query over `src` (a [`crate::source`]):
/// the feature its element names (`data-feature`), else the element
/// itself: its author label, else its visible text, else its tag. A
/// feature the click only gets from its page's route does not name it
/// (#988, D-158): it stays the click's feature, as context.
pub(crate) fn label(src: &str) -> String {
    let own = crate::own_feature(src);
    format!(
        "CASE WHEN {own} IS NOT NULL THEN feature ELSE coalesce({AUTHOR_LABEL}, {TEXT}, {TAG}, '?') END"
    )
}

/// 1 for a rage click, else 0.
const RAGE: &str = "CASE WHEN properties LIKE '%\"$rage\":true%' THEN 1 ELSE 0 END";

impl Viewport {
    /// Every class, narrowest first.
    pub const ALL: [Self; 3] = [Self::Mobile, Self::Tablet, Self::Desktop];

    /// The class named `s` (`mobile`, `tablet`, `desktop`); `None` for
    /// anything else.
    #[must_use]
    pub fn parse(s: &str) -> Option<Self> {
        match s.trim() {
            "mobile" => Some(Self::Mobile),
            "tablet" => Some(Self::Tablet),
            "desktop" => Some(Self::Desktop),
            _ => None,
        }
    }

    /// Its name.
    #[must_use]
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Mobile => "mobile",
            Self::Tablet => "tablet",
            Self::Desktop => "desktop",
        }
    }

    /// The class of a viewport `width`, in pixels.
    #[must_use]
    pub const fn of(width: i64) -> Self {
        if width < TABLET_FROM {
            Self::Mobile
        } else if width < DESKTOP_FROM {
            Self::Tablet
        } else {
            Self::Desktop
        }
    }

    /// SQL keeping the rows whose width `expr` falls in this class.
    fn clause(self, expr: &str) -> String {
        match self {
            Self::Mobile => format!("{expr} < {TABLET_FROM}"),
            Self::Tablet => format!("{expr} >= {TABLET_FROM} AND {expr} < {DESKTOP_FROM}"),
            Self::Desktop => format!("{expr} >= {DESKTOP_FROM}"),
        }
    }
}

/// ` AND <clause>` for `viewport` over the width `expr`, or nothing.
fn only(viewport: Option<Viewport>, expr: &str) -> String {
    viewport.map_or_else(String::new, |v| format!(" AND {}", v.clause(expr)))
}

/// A clicked element.
#[derive(Debug, Clone, Serialize)]
pub struct Hotspot {
    /// The feature its element names (`data-feature`), else its author
    /// label (`aria-label`, `title`), else its visible text, else its tag.
    pub label: String,
    /// The feature of the map that claims the click, when one does.
    pub feature: Option<String>,
    /// Clicks.
    pub clicks: i64,
    /// Rage clicks (3 fast clicks on the same element).
    pub rage: i64,
}

/// One page.
#[derive(Debug, Clone, Default, Serialize)]
pub struct PageStats {
    /// Path.
    pub path: String,
    /// The feature of the map whose routes hold it (its current key).
    #[serde(skip_serializing_if = "Option::is_none")]
    pub feature: Option<String>,
    /// Page views.
    pub views: i64,
    /// Everyone who viewed it, users and anonymous visitors (#1168, D-193).
    pub all_visitors: i64,
    /// Median deepest scroll, % of the page.
    pub median_scroll: f64,
    /// Share of page visits that reached half the page.
    pub reach_half: f64,
    /// Share that reached the end (90%+).
    pub reach_end: f64,
    /// Most clicked elements.
    pub hotspots: Vec<Hotspot>,
    /// The visits that sent a Web Vital on it, and those where none was over
    /// its good limit there (#1391); absent when none sent one.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub fast: Option<crate::performance::Visits>,
    /// Its recorded sessions, and those with a click without effect on it
    /// (#1391); absent when none was recorded.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub recorded: Option<crate::page_speed::RecordedPage>,
}

/// The order of the pages listed (#1391).
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum PageSort {
    /// The most viewed first.
    #[default]
    Views,
    /// The most people first ([`PageStats::all_visitors`]).
    People,
    /// By address.
    Path,
}

impl PageSort {
    /// The order named `s`.
    #[must_use]
    pub fn parse(s: &str) -> Option<Self> {
        match s {
            "views" => Some(Self::Views),
            "people" => Some(Self::People),
            "path" => Some(Self::Path),
            _ => None,
        }
    }

    fn sql(self) -> &'static str {
        match self {
            Self::Views => "views DESC, path",
            Self::People => "visitors DESC, views DESC, path",
            Self::Path => "path",
        }
    }
}

/// Which pages are listed, and over what.
#[derive(Debug, Clone, Copy)]
pub(crate) struct PagesAsk<'a> {
    /// The period.
    pub period: &'a crate::PagePeriod,
    /// The hotspots count only the clicks of this class.
    pub viewport: Option<Viewport>,
    /// Only the addresses that hold this text, whatever its case.
    pub search: Option<&'a str>,
    /// Their order.
    pub sort: PageSort,
    /// How many.
    pub limit: usize,
}

/// Pages [`pages`] lists.
pub const PAGES: usize = 15;
/// Pages one answer lists, at most.
pub const MAX_PAGES: usize = 100;
/// Hotspots per page in [`pages`].
pub const PAGE_HOTSPOTS: usize = 5;

/// The 15 most viewed pages of 30 days (or of the period of `f`) with their
/// scroll depth and click hotspots. With `viewport`, the hotspots count only
/// the clicks of that class; views, visitors and scroll depth count every
/// device (a scroll and most page views carry no viewport width).
pub async fn pages(
    q: &QueryEngine,
    project: &str,
    src: &str,
    f: &Filters,
    viewport: Option<Viewport>,
) -> Result<Vec<PageStats>> {
    let period = f.period(q, project, DAYS).await?;
    let ask = PagesAsk {
        period: &period,
        viewport,
        search: None,
        sort: PageSort::Views,
        limit: PAGES,
    };
    Ok(listed(q, project, src, f, &ask).await?.0)
}

/// Days read when nothing else is asked.
pub(crate) const DAYS: i64 = 30;

/// ` AND path IN (…)` for `paths`, or nothing when one of them is longer than
/// a query value may be: the read then takes every page.
fn only_paths(params: &mut openlens_sqlgen::Params, paths: &[String]) -> String {
    let mut all = params.clone();
    let bound: Option<Vec<String>> = paths.iter().map(|p| all.bind(p).ok()).collect();
    match bound {
        Some(b) if !b.is_empty() => {
            *params = all;
            format!(" AND path IN ({})", b.join(", "))
        }
        _ => String::new(),
    }
}

/// The pages `ask` asks for, and how many there are in all.
pub(crate) async fn listed(
    q: &QueryEngine,
    project: &str,
    src: &str,
    f: &Filters,
    ask: &PagesAsk<'_>,
) -> Result<(Vec<PageStats>, i64)> {
    let mut params = f.params()?;
    let w = ask.period.clause(f)?;
    let found = match ask.search {
        None => String::new(),
        Some(s) => format!(
            " AND strpos(lower(path), {}) > 0",
            crate::bind(&mut params, &s.to_lowercase())?
        ),
    };
    let views_sql = format!(
        "SELECT path, views, visitors, count(*) OVER () AS total FROM \
           (SELECT path, count(*) AS views, {visitors} AS visitors FROM {src} \
            WHERE {w} AND event = '$pageview' AND path IS NOT NULL{found} GROUP BY path) p \
         ORDER BY {order} LIMIT {limit}",
        visitors = crate::population::visitors_over("timestamp", ask.period.span()),
        order = ask.sort.sql(),
        limit = ask.limit.clamp(1, MAX_PAGES),
    );
    let views = q.with_params(&params).sql(project, &views_sql).await?.rows;
    let total = views.first().map_or(0, |r| int(r, "total"));
    let paths: Vec<String> = views.iter().filter_map(|r| text(r, "path")).collect();
    if paths.is_empty() {
        return Ok((Vec::new(), total));
    }
    let mut params = f.params()?;
    let w = format!("{w}{}", only_paths(&mut params, &paths));
    let q = &q.with_params(&params);
    let scroll_sql = format!(
        "SELECT path, approx_median(d) AS med, avg(CASE WHEN d >= 50 THEN 1.0 ELSE 0.0 END) AS half, \
         avg(CASE WHEN d >= 90 THEN 1.0 ELSE 0.0 END) AS reach_end FROM ( \
           SELECT path, session_id, max(CAST(regexp_match(properties, '\"\\$depth\":([0-9]+)')[1] AS DOUBLE)) AS d \
           FROM {src} WHERE {w} AND event = '$scroll' AND path IS NOT NULL GROUP BY path, session_id) s \
         WHERE d IS NOT NULL GROUP BY path"
    );
    let vf = only(ask.viewport, "vw");
    let label = label(src);
    let clicks_sql = format!(
        "SELECT path, label, feat, clicks, rage FROM ( \
           SELECT path, label, feat, clicks, rage, \
             row_number() OVER (PARTITION BY path ORDER BY clicks DESC, label) AS rk FROM ( \
             SELECT path, label, feat, count(*) AS clicks, sum(rage) AS rage FROM ( \
               SELECT path, {label} AS label, feature AS feat, {RAGE} AS rage, {VW} AS vw \
               FROM {src} WHERE {w} AND event = '$click' AND path IS NOT NULL) c \
             WHERE true{vf} GROUP BY path, label, feat) g) r \
         WHERE rk <= {PAGE_HOTSPOTS} ORDER BY path, rk"
    );
    let (scroll, clicks, fast) = futures::join!(
        q.sql(project, &scroll_sql),
        q.sql(project, &clicks_sql),
        crate::page_speed::fast(q, project, src, &w),
    );
    let (scroll, clicks, mut fast) = (scroll?.rows, clicks?.rows, fast?);
    let pages = views
        .iter()
        .map(|r| {
            let path = text(r, "path").unwrap_or_default();
            let s = scroll
                .iter()
                .find(|x| text(x, "path").as_deref() == Some(path.as_str()));
            let hotspots = clicks
                .iter()
                .filter(|x| text(x, "path").as_deref() == Some(path.as_str()))
                .take(PAGE_HOTSPOTS)
                .map(hotspot)
                .collect();
            PageStats {
                views: int(r, "views"),
                all_visitors: int(r, "visitors"),
                median_scroll: s.map_or(-1.0, |x| float(x, "med")),
                reach_half: s.map_or(0.0, |x| float(x, "half")),
                reach_end: s.map_or(0.0, |x| float(x, "reach_end")),
                hotspots,
                fast: fast.remove(&path),
                path,
                ..PageStats::default()
            }
        })
        .collect();
    Ok((pages, total))
}

/// A hotspot from a row with `label`, `feat`, `clicks` and `rage`.
fn hotspot(x: &Map<String, Value>) -> Hotspot {
    Hotspot {
        label: text(x, "label").unwrap_or_default(),
        feature: text(x, "feat"),
        clicks: int(x, "clicks"),
        rage: int(x, "rage"),
    }
}

/// Click positions on one page, bucketed for a heatmap: 50 columns (2% of
/// the viewport width each) by 20-pixel rows, last 30 days.
#[derive(Debug, Clone, Default, Serialize)]
pub struct ClickMap {
    /// Page path.
    pub path: String,
    /// `(column 0..50, row, clicks, rage clicks)`, busiest first.
    pub cells: Vec<(i64, i64, i64, i64)>,
    /// Clicks with a position.
    pub clicks: i64,
    /// Median viewport width of those clicks, in pixels.
    pub viewport: i64,
}

/// Columns of a click map.
pub const MAP_COLUMNS: i64 = 50;
/// Row height of a click map, in pixels.
pub const MAP_ROW: i64 = 20;
/// The most cells a click map holds.
pub const MAP_CELLS: usize = 3000;

/// The click map of `path`: at most `cells` cells, busiest first (never
/// more than [`MAP_CELLS`]); with `viewport`, only the clicks of that
/// class.
pub async fn click_map(
    q: &QueryEngine,
    project: &str,
    src: &str,
    f: &Filters,
    path: &str,
    viewport: Option<Viewport>,
    cells: usize,
) -> Result<ClickMap> {
    let mut params = f.params()?;
    let w = f.clause(30)?;
    let p = crate::bind(&mut params, path)?;
    let q = &q.with_params(&params);
    let limit = cells.min(MAP_CELLS);
    let vf = only(viewport, "vw");
    let base = format!(
        "SELECT CAST(regexp_match(properties, '\"\\$x\":([0-9.]+)')[1] AS DOUBLE) AS x, \
                CAST(regexp_match(properties, '\"\\$y\":([0-9]+)')[1] AS DOUBLE) AS y, \
                {VW} AS vw, {RAGE} AS rage \
         FROM {src} WHERE {w} AND event = '$click' AND path = {p}"
    );
    let cells_sql = format!(
        "SELECT CAST(least(floor(x * {MAP_COLUMNS}), {MAP_COLUMNS} - 1) AS BIGINT) AS cx, CAST(floor(y / {MAP_ROW}) AS BIGINT) AS cy, \
                count(*) AS n, sum(rage) AS rage \
         FROM ({base}) c WHERE x IS NOT NULL AND y IS NOT NULL AND x <= 1 AND y < 30000{vf} \
         GROUP BY 1, 2 ORDER BY n DESC LIMIT {limit}"
    );
    let totals_sql = format!(
        "SELECT count(*) AS n, approx_median(vw) AS vw FROM ({base}) c WHERE x IS NOT NULL AND y IS NOT NULL{vf}"
    );
    let (cells, totals) = futures::join!(q.sql(project, &cells_sql), q.sql(project, &totals_sql));
    let t = totals?.rows;
    Ok(ClickMap {
        path: path.to_owned(),
        cells: cells?
            .rows
            .iter()
            .map(|r| (int(r, "cx"), int(r, "cy"), int(r, "n"), int(r, "rage")))
            .collect(),
        clicks: t.first().map_or(0, |r| int(r, "n")),
        viewport: t.first().map_or(0, |r| float(r, "vw") as i64),
    })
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

/// The most clicked elements [`page_elements`] lists.
pub const PAGE_ELEMENTS: usize = 20;

/// What is clicked on `path`: the 20 most clicked elements (by the feature
/// their element names, else author label, text or tag; with `viewport`,
/// only the clicks of that class), and every click of the page per viewport class.
pub async fn page_elements(
    q: &QueryEngine,
    project: &str,
    src: &str,
    f: &Filters,
    path: &str,
    viewport: Option<Viewport>,
) -> Result<(Vec<Hotspot>, Vec<ViewportClicks>)> {
    let mut params = f.params()?;
    let w = f.clause(30)?;
    let p = crate::bind(&mut params, path)?;
    let q = &q.with_params(&params);
    let vf = only(viewport, "vw");
    let label = label(src);
    let base = format!(
        "SELECT {label} AS label, feature AS feat, {RAGE} AS rage, {VW} AS vw \
         FROM {src} WHERE {w} AND event = '$click' AND path = {p}"
    );
    let elements_sql = format!(
        "SELECT label, feat, count(*) AS clicks, sum(rage) AS rage FROM ({base}) c \
         WHERE true{vf} GROUP BY label, feat ORDER BY clicks DESC LIMIT {PAGE_ELEMENTS}"
    );
    let classes_sql = format!(
        "SELECT CASE WHEN vw IS NULL THEN 'unknown' WHEN vw < {TABLET_FROM} THEN 'mobile' \
                WHEN vw < {DESKTOP_FROM} THEN 'tablet' ELSE 'desktop' END AS v, count(*) AS n \
         FROM ({base}) c GROUP BY 1"
    );
    let (elements, classes) =
        futures::join!(q.sql(project, &elements_sql), q.sql(project, &classes_sql));
    let elements = elements?.rows.iter().map(hotspot).collect();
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

/// An element of a page with the people who clicked it, for who may not see
/// what only a few did.
pub(crate) struct ClickedBy {
    /// The element.
    pub(crate) spot: Hotspot,
    /// Its label is the feature it names.
    pub(crate) is_feature: bool,
    /// The people who clicked it, users or not. Those with another id every
    /// day count as many as on an average day it was clicked (D-369).
    pub(crate) people: i64,
}

/// Elements [`clicked`] reads, at most.
const CLICKED: usize = 100;

/// The most clicked elements of `path` over `span`, most first.
pub(crate) async fn clicked(
    q: &QueryEngine,
    project: &str,
    src: &str,
    f: &Filters,
    path: &str,
    span: crate::Span,
) -> Result<Vec<ClickedBy>> {
    let mut params = f.params()?;
    let w = f.clause_span(span, chrono::Utc::now())?;
    let p = crate::bind(&mut params, path)?;
    let q = &q.with_params(&params);
    let sql = format!(
        "SELECT label, feat, own, count(*) AS clicks, sum(rage) AS rage, \
           count(DISTINCT CASE WHEN NOT day_id THEN distinct_id END) \
           + count(DISTINCT CASE WHEN day_id THEN distinct_id END) \
             / greatest(count(DISTINCT CASE WHEN day_id THEN date END), 1) AS people FROM ( \
           SELECT {label} AS label, feature AS feat, {own} IS NOT NULL AS own, {RAGE} AS rage, \
             distinct_id, date, (starts_with(distinct_id, '{visitor}') \
             OR starts_with(distinct_id, '{user}')) AS day_id \
           FROM {src} WHERE {w} AND event = '$click' AND path = {p}) c \
         GROUP BY label, feat, own ORDER BY clicks DESC, label LIMIT {CLICKED}",
        label = label(src),
        own = crate::own_feature(src),
        visitor = daily_id::VISITOR,
        user = daily_id::USER,
    );
    let read = q.sql(project, &sql).await?;
    Ok(read
        .rows
        .iter()
        .map(|r| ClickedBy {
            spot: hotspot(r),
            is_feature: r.get("own").and_then(Value::as_bool).unwrap_or_default(),
            people: int(r, "people"),
        })
        .collect())
}

/// Recent sessions that viewed `path` (newest first, at most 200), to find a
/// recording to draw a heatmap over.
pub async fn sessions_on_path(
    q: &QueryEngine,
    project: &str,
    src: &str,
    f: &Filters,
    path: &str,
) -> Result<Vec<String>> {
    let mut params = f.params()?;
    let w = f.clause(30)?;
    let sql = format!(
        "SELECT session_id, max(timestamp) AS t FROM {src} WHERE {w} AND event = '$pageview' AND path = {} \
         AND session_id IS NOT NULL GROUP BY session_id ORDER BY t DESC LIMIT 200",
        crate::bind(&mut params, path)?
    );
    let q = &q.with_params(&params);
    Ok(q.sql(project, &sql)
        .await?
        .rows
        .iter()
        .filter_map(|r| text(r, "session_id"))
        .collect())
}

/// Answers to one micro-survey, last 30 days.
#[derive(Debug, Clone, Default, Serialize)]
pub struct SurveyResults {
    /// Survey key.
    pub key: String,
    /// `(answer, count)`, most frequent first.
    pub answers: Vec<(String, i64)>,
    /// People who closed it without answering.
    pub dismissed: i64,
    /// Mean answer, for ratings (1–5).
    pub mean: Option<f64>,
    /// Mean rating per canonical role, for ratings.
    pub by_role: Vec<(String, f64, i64)>,
    /// Latest free-text answers (at most 10), newest first.
    pub latest_text: Vec<String>,
}

/// Results of every survey seen in the last 30 days.
pub async fn survey_results(
    q: &QueryEngine,
    project: &str,
    src: &str,
    f: &Filters,
) -> Result<Vec<SurveyResults>> {
    let q = &q.with_params(&f.params()?);
    let w = f.clause(30)?;
    let base = format!(
        "SELECT regexp_match(properties, '\"\\$survey\":\"([a-z0-9_-]+)\"')[1] AS k, \
                coalesce(regexp_match(properties, '\"\\$answer\":\"((?:[^\"\\\\]|\\\\.){{0,500}})\"')[1], \
                         regexp_match(properties, '\"\\$answer\":([0-9]+)')[1]) AS a, \
                CASE WHEN properties LIKE '%\"$dismissed\":true%' THEN 1 ELSE 0 END AS d, \
                role, timestamp \
         FROM {src} WHERE {w} AND event = '$survey'"
    );
    let counts_sql = format!(
        "SELECT k, a, d, count(*) AS n FROM ({base}) s WHERE k IS NOT NULL GROUP BY k, a, d ORDER BY n DESC LIMIT 2000"
    );
    let roles_sql = format!(
        "SELECT k, coalesce(role, 'not identified') AS role, avg(TRY_CAST(a AS DOUBLE)) AS m, count(*) AS n \
         FROM ({base}) s WHERE k IS NOT NULL AND d = 0 AND TRY_CAST(a AS DOUBLE) BETWEEN 1 AND 5 GROUP BY k, role"
    );
    let text_sql = format!(
        "SELECT k, a FROM ({base}) s WHERE k IS NOT NULL AND d = 0 AND a IS NOT NULL \
         AND TRY_CAST(a AS DOUBLE) IS NULL AND a NOT IN ('yes', 'no') ORDER BY timestamp DESC LIMIT 200"
    );
    let (counts, roles, texts) = futures::join!(
        q.sql(project, &counts_sql),
        q.sql(project, &roles_sql),
        q.sql(project, &text_sql)
    );
    let (counts, roles, texts) = (counts?.rows, roles?.rows, texts?.rows);
    let mut out: Vec<SurveyResults> = Vec::new();
    for r in &counts {
        let Some(k) = text(r, "k") else { continue };
        let idx = match out.iter().position(|x| x.key == k) {
            Some(i) => i,
            None => {
                out.push(SurveyResults {
                    key: k.clone(),
                    ..Default::default()
                });
                out.len() - 1
            }
        };
        let n = int(r, "n");
        if int(r, "d") == 1 {
            out[idx].dismissed += n;
        } else if let Some(a) = text(r, "a") {
            out[idx].answers.push((unescaped(a), n));
        }
    }
    for s in &mut out {
        let rated: Vec<(f64, i64)> = s
            .answers
            .iter()
            .filter_map(|(a, n)| {
                a.parse::<f64>()
                    .ok()
                    .filter(|v| (1.0..=5.0).contains(v))
                    .map(|v| (v, *n))
            })
            .collect();
        let total: i64 = rated.iter().map(|x| x.1).sum();
        if total > 0 {
            s.mean = Some(rated.iter().map(|(v, n)| v * *n as f64).sum::<f64>() / total as f64);
        }
        s.by_role = roles
            .iter()
            .filter(|r| text(r, "k").as_deref() == Some(s.key.as_str()))
            .map(|r| {
                (
                    text(r, "role").unwrap_or_default(),
                    float(r, "m"),
                    int(r, "n"),
                )
            })
            .collect();
        s.latest_text = texts
            .iter()
            .filter(|r| text(r, "k").as_deref() == Some(s.key.as_str()))
            .filter_map(|r| text(r, "a"))
            .take(10)
            .map(unescaped)
            .collect();
    }
    Ok(out)
}
