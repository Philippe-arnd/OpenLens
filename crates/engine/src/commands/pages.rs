//! Pages and their heatmap as commands (#961, rule 10): `pages.list`, the
//! most viewed pages with their scroll depth and click hotspots, and
//! `pages.click_map`, one page's click map with its most clicked elements.
//! The Pages and Heatmap tabs, `GET /api/projects/{id}/pages`, the CLI and
//! the MCP `pages` tool all run them. The rules are in [`crate::pages`].

use serde::{Deserialize, Serialize};

use super::{Access, Caller, Command, Error, Host};
use crate::page_speed::{self, Recordings};
use crate::pages::{
    self, ClickMap, Hotspot, MAP_CELLS, MAP_COLUMNS, MAP_ROW, PageSort, PageStats, PagesAsk,
    Viewport, ViewportClicks,
};
use crate::{EngineError, Filters, PagePeriod};

/// The longest page path taken, in bytes.
pub const MAX_PATH: usize = 2048;
/// The longest period asked in days: it reads events, not daily tables.
pub const MAX_DAYS: i64 = 90;

/// What the numbers count when they are split by viewport class.
const VIEWPORT_NOTE: &str = "Only clicks carry the viewport width: the hotspots and the click map \
     count the clicks of this viewport class; views, users and scroll depth count every device.";

/// Whether a count is 0, for a field left out then.
fn is_zero(n: &usize) -> bool {
    *n == 0
}

fn failed(e: EngineError) -> Error {
    match e {
        EngineError::InvalidFilter(_) => Error::Invalid(e.to_string()),
        _ => Error::Unavailable(e.to_string()),
    }
}

/// The viewport class named `v`: none when absent or empty.
fn viewport(v: Option<&str>) -> Result<Option<Viewport>, Error> {
    match v.map(str::trim) {
        None | Some("") => Ok(None),
        Some(s) => Viewport::parse(s)
            .map(Some)
            .ok_or_else(|| Error::Invalid("viewport must be mobile, tablet or desktop".to_owned())),
    }
}

/// The source the queries read: the events, with the map's roles and
/// features when the project has one.
async fn source<H: Host>(host: &H, project: &str) -> String {
    let map = host.feature_map(project).await;
    crate::source(map.as_ref().map(|(m, _)| m))
}

/// The input of `pages.list`.
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct ListInput {
    /// Project id.
    pub project: String,
    /// The board filters; the defaults (production, UTC days) when absent.
    #[serde(default)]
    pub filters: Filters,
    /// `mobile`, `tablet` or `desktop`: the hotspots count only the clicks
    /// of that class. Every device when absent.
    #[serde(default)]
    pub viewport: Option<String>,
    /// The last days read, 1 to 90; when absent, the period of `filters`,
    /// else 30 days.
    #[serde(default)]
    pub days: Option<i64>,
    /// Only the pages whose address holds this text, whatever its case.
    #[serde(default)]
    pub search: Option<String>,
    /// `views` (when absent), `people` or `path`.
    #[serde(default)]
    pub sort: Option<String>,
    /// Pages listed, 1 to 100 (15 when absent).
    #[serde(default)]
    pub limit: Option<usize>,
}

/// The pages of a period.
#[derive(Debug, Clone, Serialize)]
pub struct Pages {
    /// The period read.
    pub period: PagePeriod,
    /// How many pages were viewed in it, or are found by the search: `pages`
    /// may list fewer.
    pub total: i64,
    /// The viewport class the hotspots count, when one was asked for.
    pub viewport: Option<Viewport>,
    /// The pages, in the order asked for, each with its 5 most clicked
    /// elements.
    pub pages: Vec<PageStats>,
    /// Recordings of the period whose moments are not read yet: no page
    /// counts them.
    #[serde(skip_serializing_if = "is_zero")]
    pub recordings_unread: usize,
    /// The recordings could not be read: no page says how many it has.
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    pub recordings_failed: bool,
    /// What the numbers count, or why the list is empty.
    pub note: Option<String>,
}

/// `pages.list`: the most viewed pages, their scroll depth and hotspots.
pub struct List;

impl Command for List {
    const NAME: &'static str = "pages.list";
    const ACCESS: Access = Access::Read;
    type Input = ListInput;
    type Output = Pages;

    async fn run<H: Host>(host: &H, _: &Caller, input: ListInput) -> Result<Pages, Error> {
        let viewport = viewport(input.viewport.as_deref())?;
        let days = input.days.unwrap_or(pages::DAYS);
        if !(1..=MAX_DAYS).contains(&days) {
            return Err(Error::Invalid(format!(
                "days must be between 1 and {MAX_DAYS}"
            )));
        }
        let limit = input.limit.unwrap_or(pages::PAGES);
        if !(1..=pages::MAX_PAGES).contains(&limit) {
            return Err(Error::Invalid(format!(
                "limit must be between 1 and {}",
                pages::MAX_PAGES
            )));
        }
        let given = |v: &Option<String>| {
            let v = v.as_deref().map(str::trim).filter(|v| !v.is_empty());
            v.map(str::to_owned)
        };
        let sort = match given(&input.sort) {
            None => PageSort::default(),
            Some(s) => PageSort::parse(&s)
                .ok_or_else(|| Error::Invalid("sort must be views, people or path".to_owned()))?,
        };
        let search = given(&input.search);
        let p = host.project(&input.project).await.ok_or(Error::NotFound)?;
        let map = host.feature_map(&p.id).await.map(|(m, _)| m);
        let src = crate::source(map.as_ref());
        let q = host.query();
        let f = Filters {
            window: match input.days {
                Some(_) => crate::Window::Fixed,
                None => input.filters.window.clone(),
            },
            ..input.filters
        };
        let period = f.period(q, &p.id, days).await.map_err(failed)?;
        let ask = PagesAsk {
            period: &period,
            viewport,
            search: search.as_deref(),
            sort,
            limit,
        };
        let ((mut pages, total), recordings) = {
            let (list, recordings) = futures::join!(
                pages::listed(q, &p.id, &src, &f, &ask),
                recordings(host, &p.id, &src, &f, &period),
            );
            (list.map_err(failed)?, recordings)
        };
        // Known pages all the same when the recordings cannot be read.
        let recordings_failed = recordings.is_err();
        let recordings = recordings.unwrap_or_default();
        for page in &mut pages {
            page.feature = map
                .as_ref()
                .and_then(|m| m.feature_for_path(&page.path))
                .map(str::to_owned);
            page.recorded = recordings.of(&page.path);
        }
        let note = match (pages.is_empty(), &search) {
            (true, Some(_)) => Some("No page viewed in this period has this text.".to_owned()),
            (true, None) if input.days.is_none() && f.window == crate::Window::Fixed => {
                Some("No page view in the last 30 days.".to_owned())
            }
            (true, None) => Some("No page view in this period.".to_owned()),
            (false, _) => viewport.map(|_| VIEWPORT_NOTE.to_owned()),
        };
        Ok(Pages {
            period,
            total,
            viewport,
            pages,
            recordings_unread: recordings.unread,
            recordings_failed,
            note,
        })
    }
}

/// What the files beside the recordings of `period` say of each page, those
/// that `f` keeps.
async fn recordings<H: Host>(
    host: &H,
    project: &str,
    src: &str,
    f: &Filters,
    period: &PagePeriod,
) -> Result<Recordings, String> {
    let (since, until) = period.bounds();
    let (root, pid) = (host.data_dir().to_path_buf(), project.to_owned());
    let list = tokio::task::spawn_blocking(move || openlens_replay::list_since(&root, &pid, since))
        .await
        .map_err(|e| e.to_string())?
        .map_err(|e| e.to_string())?;
    let list = list.into_iter().filter(|s| s.started < until).collect();
    let list = page_speed::kept_by(host.query(), project, src, f, period, list)
        .await
        .map_err(|e| e.to_string())?;
    let (root, pid) = (host.data_dir().to_path_buf(), project.to_owned());
    tokio::task::spawn_blocking(move || page_speed::scan(&root, &pid, &list))
        .await
        .map_err(|e| e.to_string())
}

/// The input of `pages.click_map`.
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct ClickMapInput {
    /// Project id.
    pub project: String,
    /// The page's path, as `pages.list` names it.
    pub path: String,
    /// The board filters; the defaults (production, UTC days) when absent.
    #[serde(default)]
    pub filters: Filters,
    /// `mobile`, `tablet` or `desktop`: only the clicks of that class.
    /// Every device when absent.
    #[serde(default)]
    pub viewport: Option<String>,
    /// Cells returned, busiest first, 1 to 3000 (3000 when absent).
    #[serde(default)]
    pub cells: Option<usize>,
}

/// One page's click map, with what is clicked on it.
#[derive(Debug, Clone, Serialize)]
pub struct PageMap {
    /// The cells, as `[column, row, clicks, rage clicks]`, busiest first;
    /// the path, the clicks with a position and their median viewport
    /// width (`viewport`, in pixels).
    #[serde(flatten)]
    pub map: ClickMap,
    /// Columns of the map: a cell is 1/`columns` of the viewport width.
    pub columns: i64,
    /// Height of a row of cells, in page pixels.
    pub row: i64,
    /// The viewport class counted, when one was asked for.
    pub viewport_class: Option<Viewport>,
    /// Every click of the page per viewport class (`unknown`: without a
    /// width), whatever `viewport` asked: which class to read.
    pub viewports: Vec<ViewportClicks>,
    /// The 20 most clicked elements, by feature, else visible text, else
    /// tag (with rage clicks): dynamic pages make pixels lie, elements do
    /// not.
    pub elements: Vec<Hotspot>,
    /// What the numbers count, or why the map is empty.
    pub note: Option<String>,
}

/// `pages.click_map`: one page's click map and most clicked elements.
pub struct GetClickMap;

impl Command for GetClickMap {
    const NAME: &'static str = "pages.click_map";
    const ACCESS: Access = Access::Read;
    type Input = ClickMapInput;
    type Output = PageMap;

    async fn run<H: Host>(host: &H, _: &Caller, input: ClickMapInput) -> Result<PageMap, Error> {
        let path = input.path.trim();
        if path.is_empty() {
            return Err(Error::Invalid("path is required".to_owned()));
        }
        if path.len() > MAX_PATH {
            return Err(Error::Invalid(format!(
                "path is longer than {MAX_PATH} bytes"
            )));
        }
        let cells = input.cells.unwrap_or(MAP_CELLS);
        if !(1..=MAP_CELLS).contains(&cells) {
            return Err(Error::Invalid(format!(
                "cells must be between 1 and {MAP_CELLS}"
            )));
        }
        let viewport = viewport(input.viewport.as_deref())?;
        let p = host.project(&input.project).await.ok_or(Error::NotFound)?;
        let src = source(host, &p.id).await;
        let q = host.query();
        let f = &input.filters;
        let (map, elements) = futures::join!(
            pages::click_map(q, &p.id, &src, f, path, viewport, cells),
            pages::page_elements(q, &p.id, &src, f, path, viewport),
        );
        let map = map.map_err(failed)?;
        let (elements, viewports) = elements.map_err(failed)?;
        let note = if map.clicks == 0 && elements.is_empty() {
            Some("No click on this page in the last 30 days.".to_owned())
        } else {
            viewport.map(|_| VIEWPORT_NOTE.to_owned())
        };
        Ok(PageMap {
            map,
            columns: MAP_COLUMNS,
            row: MAP_ROW,
            viewport_class: viewport,
            viewports,
            elements,
            note,
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn viewport_classes_split_at_fixed_widths_and_refuse_other_names() {
        // Each boundary belongs to the wider class.
        assert_eq!(Viewport::of(pages::TABLET_FROM - 1), Viewport::Mobile);
        assert_eq!(Viewport::of(pages::TABLET_FROM), Viewport::Tablet);
        assert_eq!(Viewport::of(pages::DESKTOP_FROM - 1), Viewport::Tablet);
        assert_eq!(Viewport::of(pages::DESKTOP_FROM), Viewport::Desktop);
        for v in Viewport::ALL {
            assert_eq!(viewport(Some(v.as_str())), Ok(Some(v)));
        }
        assert_eq!(viewport(Some(" ")), Ok(None));
        assert!(viewport(Some("phone")).is_err());
    }
}
