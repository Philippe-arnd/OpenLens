//! Pages and their heatmap as commands (#961, rule 10): `pages.list`, the
//! most viewed pages with their scroll depth and click hotspots, and
//! `pages.click_map`, one page's click map with its most clicked elements.
//! The Pages and Heatmap tabs, `GET /api/projects/{id}/pages`, the CLI and
//! the MCP `pages` tool all run them. The rules are in [`crate::pages`].

use serde::{Deserialize, Serialize};

use super::{Access, Caller, Command, Error, Host};
use crate::pages::{
    self, ClickMap, Hotspot, MAP_CELLS, MAP_COLUMNS, MAP_ROW, PageStats, Viewport, ViewportClicks,
};
use crate::{EngineError, Filters};

/// The longest page path taken, in bytes.
pub const MAX_PATH: usize = 2048;

/// What the numbers count when they are split by viewport class.
const VIEWPORT_NOTE: &str = "Only clicks carry the viewport width: the hotspots and the click map \
     count the clicks of this viewport class; views, users and scroll depth count every device.";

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
}

/// The most viewed pages.
#[derive(Debug, Clone, Serialize)]
pub struct Pages {
    /// The viewport class the hotspots count, when one was asked for.
    pub viewport: Option<Viewport>,
    /// The 15 most viewed pages of the last 30 days, most viewed first,
    /// each with its 5 most clicked elements.
    pub pages: Vec<PageStats>,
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
        let p = host.project(&input.project).await.ok_or(Error::NotFound)?;
        let src = source(host, &p.id).await;
        let pages = pages::pages(host.query(), &p.id, &src, &input.filters, viewport)
            .await
            .map_err(failed)?;
        let note = if pages.is_empty() {
            Some("No page view in the last 30 days.".to_owned())
        } else {
            viewport.map(|_| VIEWPORT_NOTE.to_owned())
        };
        Ok(Pages {
            viewport,
            pages,
            note,
        })
    }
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
