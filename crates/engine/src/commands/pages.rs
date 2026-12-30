//! Pages and their heatmap as commands (#961, rule 10): `pages.list`, the
//! most viewed pages with their scroll depth and click hotspots, and
//! `pages.click_map`, one page's click map with its most clicked elements.
//! The Pages and Heatmap tabs, `GET /api/projects/{id}/pages`, the CLI and
//! the MCP `pages` tool all run them. The rules are in [`crate::pages`].

use serde::{Deserialize, Serialize};

use super::{Access, Caller, Command, Error, Host, frictions};
use crate::pages::{
    self, At, ClickMap, Element, MAP_CELLS, MAP_COLUMNS, MAP_ROW, PAGE_ELEMENTS, PageStats,
    Reached, Viewport, ViewportClicks,
};
use crate::{EngineError, Filters, PagePeriod};

/// The longest page path taken, in bytes.
pub const MAX_PATH: usize = 2048;
/// The most days a click map reads (D-028): it reads the clicks one by one.
pub const MAX_DAYS: i64 = 30;
/// The most days of recordings read for the clicks without effect: what
/// `frictions.list` takes.
const DEAD_DAYS: i64 = 14;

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
    /// Their window is the period, at most 30 days; a fixed one reads the
    /// last 30.
    #[serde(default)]
    pub filters: Filters,
    /// `mobile`, `tablet` or `desktop`: only the clicks of that class.
    /// Every device when absent.
    #[serde(default)]
    pub viewport: Option<String>,
    /// Cells returned, busiest first, 1 to 3000 (3000 when absent).
    #[serde(default)]
    pub cells: Option<usize>,
    /// Leave `scroll` out, for a page that does not show it.
    #[serde(default)]
    pub no_scroll: bool,
    /// Leave `dead` out, for a page that does not show it: it reads
    /// recordings.
    #[serde(default)]
    pub no_dead: bool,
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
    /// tag, with who clicked them, their rage clicks and where they are:
    /// dynamic pages make pixels lie, elements do not.
    pub elements: Vec<Element>,
    /// The days read.
    pub period: PagePeriod,
    /// Who viewed the page, and how far they went. None when it could not
    /// be read, or was not asked for.
    pub scroll: Option<Reached>,
    /// The clicks that did nothing, from the recordings. None when they were
    /// not asked for.
    pub dead: Option<Dead>,
    /// What the numbers count, or why the map is empty.
    pub note: Option<String>,
}

/// The clicks without effect on a page: read from its recordings, so over
/// their own days.
#[derive(Debug, Clone, Default, Serialize)]
pub struct Dead {
    /// The days read, ending now.
    pub days: i64,
    /// The recorded sessions read, on any page.
    pub recordings: usize,
    /// There were more: the most recent are read.
    pub capped: bool,
    /// Where it happened, the most sessions first. None when nothing was
    /// recorded, or when it could not be read: `note` says which.
    pub elements: Option<Vec<DeadElement>>,
    /// What is counted, or why there is nothing to count.
    pub note: String,
}

/// An element whose clicks did nothing.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct DeadElement {
    /// Its label, as in `elements`; none when the recording has none.
    pub label: Option<String>,
    /// People.
    pub people: usize,
    /// Recorded sessions.
    pub sessions: usize,
    /// Up to 3 of these sessions, the latest first.
    pub examples: Vec<String>,
    /// Where it is, when one of the clicked elements has this label.
    pub at: Option<At>,
}

/// Where the element labelled `label` is, among those clicked.
fn place(elements: &[Element], label: Option<&str>) -> Option<At> {
    elements
        .iter()
        .find(|e| label == Some(e.spot.label.as_str()))?
        .at
}

/// The clicks without effect on `path`, placed where `elements` are.
async fn dead<H: Host>(
    host: &H,
    caller: &Caller,
    project: &str,
    f: &Filters,
    path: &str,
    elements: &[Element],
) -> Dead {
    let input = frictions::ListInput {
        project: project.to_owned(),
        days: Some(DEAD_DAYS),
        path: Some(path.to_owned()),
        release: f.release.clone(),
        environment: Some(f.environment.clone()),
        kind: Some("dead_click".to_owned()),
        ..frictions::ListInput::default()
    };
    let out = Dead {
        days: DEAD_DAYS,
        ..Dead::default()
    };
    let Ok(read) = Box::pin(frictions::List::run(host, caller, input)).await else {
        return Dead {
            note: "The recordings could not be read.".to_owned(),
            ..out
        };
    };
    let out = Dead {
        recordings: read.sample.kept,
        capped: read.sample.capped,
        ..out
    };
    if read.sample.kept == 0 {
        return Dead {
            note: format!("No session was recorded in the last {DEAD_DAYS} days."),
            ..out
        };
    }
    let groups = read.groups.into_iter().map(|g| DeadElement {
        at: place(elements, g.element.as_deref()),
        label: g.element,
        people: g.users,
        sessions: g.sessions,
        examples: g.examples.into_iter().map(|x| x.session).collect(),
    });
    Dead {
        elements: Some(groups.collect()),
        note: format!(
            "From the recorded sessions of the last {DEAD_DAYS} days, every role and device."
        ),
        ..out
    }
}

/// `pages.click_map`: one page's click map and most clicked elements.
pub struct GetClickMap;

impl Command for GetClickMap {
    const NAME: &'static str = "pages.click_map";
    const ACCESS: Access = Access::Read;
    type Input = ClickMapInput;
    type Output = PageMap;

    async fn run<H: Host>(
        host: &H,
        caller: &Caller,
        input: ClickMapInput,
    ) -> Result<PageMap, Error> {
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
        let period = input.filters.period(q, &p.id, MAX_DAYS).await;
        let period = period.map_err(failed)?;
        if period.days > MAX_DAYS {
            return Err(Error::Invalid(format!(
                "a click map reads at most {MAX_DAYS} days, since it reads each click: choose a shorter period"
            )));
        }
        // The days of the period: those of UTC with anonymous users.
        let daily = q.daily(&p.id).await;
        let daily = daily.map_err(|e| Error::Unavailable(e.to_string()))?;
        let f = &input.filters.on_days_of(daily);
        let over = (f, &period);
        let (map, elements, scroll) = futures::join!(
            pages::click_map(q, &p.id, &src, over, path, viewport, cells),
            pages::page_elements(q, &p.id, &src, over, path, viewport),
            async {
                if input.no_scroll {
                    return None;
                }
                pages::page_reached(q, &p.id, &src, over, path).await.ok()
            },
        );
        let map = map.map_err(failed)?;
        let (mut elements, viewports) = elements.map_err(failed)?;
        let dead = if input.no_dead {
            None
        } else {
            Some(dead(host, caller, &p.id, f, path, &elements).await)
        };
        elements.truncate(PAGE_ELEMENTS);
        let note = if map.clicks == 0 && elements.is_empty() {
            Some(format!(
                "No click on this page, {} to {}.",
                period.from, period.to
            ))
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
            period,
            scroll,
            dead,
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

    /// A dead click is where the clicked element with its label is; without
    /// one it has no place, and is listed all the same.
    #[test]
    fn a_click_without_effect_is_placed_by_its_label() {
        let at = At { x: 0.5, y: 300 };
        let element = |label: &str, at| Element {
            spot: pages::Hotspot {
                label: label.into(),
                feature: None,
                clicks: 1,
                rage: 0,
            },
            people: 1,
            tag: None,
            at,
        };
        let all = [element("Save", Some(at)), element("Close", None)];
        assert_eq!(place(&all, Some("Save")), Some(at));
        for label in [Some("Close"), Some("Help"), None] {
            assert_eq!(place(&all, label), None);
        }
    }
}
