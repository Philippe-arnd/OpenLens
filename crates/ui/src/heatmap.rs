//! The heatmap of a page, and its overlay on a recorded visit.

use openlens_engine::commands::pages::{Dead, DeadElement};
use openlens_engine::{At, ClickMap, Element, Reached};

use super::*;
use crate::draw::{Tone, n1, thin_bar};
use crate::rows::{Choice, segmented};

/// The heatmap of one page, with the filters of the page that links to it.
pub(crate) fn heatmap_href(pid: &str, path: &str, f: &Filters) -> String {
    crate::explore::filtered_href(pid, "/heatmap", f, &[("path", path)])
}

/// The three views, by their name in the address: the clicks, those that did
/// nothing, and how far down the visits go. `rage` was the view of the rage
/// clicks: an address saved then still opens.
const VIEWS: [(&str, &str); 3] = [
    ("clicks", "Clicks"),
    ("rage", "Without effect"),
    ("scroll", "How far"),
];

/// The view asked for, by its name in the address; the clicks for a name
/// nobody knows.
#[must_use]
pub fn heatmap_mode(asked: Option<&str>) -> &'static str {
    VIEWS
        .iter()
        .find(|(k, _)| Some(*k) == asked)
        .map_or("clicks", |(k, _)| k)
}

/// The page's own query, kept when a filter changes.
#[must_use]
pub fn heatmap_own<'a>(path: &'a str, mode: &'static str) -> Vec<(&'a str, &'a str)> {
    [
        ("path", path),
        ("mode", if mode == "clicks" { "" } else { mode }),
    ]
    .into_iter()
    .filter(|(_, v)| !v.is_empty())
    .collect()
}

/// What was read of the page drawn.
#[derive(Clone, Copy)]
pub struct HeatmapRead<'a> {
    /// The places of the clicks.
    pub map: &'a ClickMap,
    /// The most clicked elements, the most clicks first.
    pub elements: &'a [Element],
    /// Who viewed the page, and how far they went; none when it could not
    /// be read.
    pub scroll: Option<&'a Reached>,
    /// The clicks without effect, in their view only.
    pub dead: Option<&'a Dead>,
    /// The first and the last day read (`YYYY-MM-DD`).
    pub days: (&'a str, &'a str),
}

/// What the heatmap page shows.
pub struct HeatmapView<'a> {
    /// The page drawn; empty before any page view.
    pub path: &'a str,
    /// The view, from [`heatmap_mode`].
    pub mode: &'static str,
    /// What was read of it, or why it cannot be shown. None before any page
    /// view.
    pub read: Option<Result<HeatmapRead<'a>, &'a str>>,
    /// The link to the same map over a recorded visit, when there is one.
    pub overlay: Option<&'a str>,
    /// The most viewed pages: the picker's suggestions.
    pub pages: &'a [openlens_engine::PageStats],
    /// The lists of the filter bar.
    pub bar: &'a Board,
    /// The filters of the map.
    pub filters: &'a Filters,
}

/// `n` people, as the subject of a sentence.
fn people(n: i64) -> String {
    let who = if n == 1 { "person" } else { "people" };
    format!("{} {who}", compact(n))
}

/// The width of the sketch, in its own units.
const WIDE: f64 = 640.0;
/// The shortest and the tallest sketch: a long page is drawn closer.
const TALL: (f64, f64) = (360.0, 1600.0);
/// The height of the box of an element.
const BOX: f64 = 30.0;

/// How the page's pixels are drawn: its height, and what a pixel becomes
/// from top to bottom.
struct Scale {
    height: f64,
    down: f64,
}

impl Scale {
    /// The scale that shows every one of these places, in pixels from the
    /// top of the page.
    fn of(viewport: i64, places: impl Iterator<Item = i64>) -> Self {
        let wide = if viewport > 0 {
            viewport as f64
        } else {
            1280.0
        };
        let bottom = places.max().unwrap_or(0).max(0) as f64 + 40.0;
        let down = (WIDE / wide).min(TALL.1 / bottom);
        Self {
            height: (bottom * down).max(TALL.0),
            down,
        }
    }

    /// The middle of a line of the click map, on the sketch.
    fn line(&self, line: i64) -> f64 {
        let row = openlens_engine::MAP_ROW;
        (line * row + row / 2) as f64 * self.down
    }
}

/// How deep the sketch goes, in pixels of the page: nearly every click is
/// above it. A click alone at the bottom of a long page would flatten all the
/// others.
fn depth(map: &ClickMap) -> Option<i64> {
    let all: i64 = map.cells.iter().map(|c| c.2).sum();
    let mut lines: Vec<(i64, i64)> = map.cells.iter().map(|c| (c.1, c.2)).collect();
    lines.sort_unstable();
    let mut seen = 0;
    lines
        .into_iter()
        .find(|(_, n)| {
            seen += n;
            seen * 100 >= all * 98
        })
        .map(|(line, _)| (line + 1) * openlens_engine::MAP_ROW)
}

/// The element's box on the sketch: its left, its top and its width. Its
/// size on the page is not known: the box is as wide as its name, and as the
/// clicks beside it (`near`, their places on the sketch) that are closer to
/// it than to another.
fn box_of(at: At, label: &str, scale: &Scale, near: &[f64]) -> (f64, f64, f64) {
    let middle = at.x * WIDE;
    let half = ((label.chars().count() as f64 * 8.0 + 24.0) / 2.0).clamp(28.0, 130.0);
    let edge = |far: f64, x: &f64| far.max((x - middle).abs() + 12.0).min(150.0);
    let before = near.iter().filter(|x| **x < middle).fold(half, edge);
    let after = near.iter().filter(|x| **x > middle).fold(half, edge);
    let wide = before + after;
    let left = (middle - before).clamp(4.0, WIDE - wide - 4.0);
    let top = (at.y as f64 * scale.down - BOX / 2.0).clamp(4.0, scale.height - BOX - 4.0);
    (left, top, wide)
}

/// The boxes of the elements, and their names over what is drawn between.
/// One that would cover another is left to the list.
fn boxes(elements: &[Element], scale: &Scale, dots: &[(f64, f64)], between: Markup) -> Markup {
    let shown = |at: &At| at.y as f64 * scale.down <= scale.height;
    let all: Vec<At> = elements.iter().filter_map(|e| e.at).collect();
    // The clicks on the line of an element, those closer to another left out.
    let near = |of: At| -> Vec<f64> {
        let on = |at: &At, y: f64| (at.y as f64 * scale.down - y).abs() <= BOX / 2.0;
        let far = |at: &At, x: f64| (at.x * WIDE - x).abs();
        dots.iter()
            .filter(|(x, y)| {
                let others = all.iter().filter(|a| on(a, *y));
                on(&of, *y) && far(&of, *x) <= others.fold(f64::MAX, |m, a| m.min(far(a, *x)))
            })
            .map(|(x, _)| *x)
            .collect()
    };
    let mut placed: Vec<(f64, f64, f64, &str)> = Vec::new();
    for e in elements {
        let Some(at) = e.at.filter(shown) else {
            continue;
        };
        let (x, y, w) = box_of(at, &e.spot.label, scale, &near(at));
        let covers = |p: &(f64, f64, f64, &str)| {
            x < p.0 + p.2 && p.0 < x + w && y < p.1 + BOX && p.1 < y + BOX
        };
        if !placed.iter().any(covers) {
            placed.push((x, y, w, &e.spot.label));
        }
    }
    let name = |label: &str| {
        if label.chars().count() > 29 {
            format!("{}…", label.chars().take(28).collect::<String>())
        } else {
            label.to_owned()
        }
    };
    html! {
        @for (x, y, w, _) in &placed { rect.box x=(n1(*x)) y=(n1(*y)) width=(n1(*w)) height=(BOX) rx="8" {} }
        (between)
        @for (x, y, w, label) in &placed {
            text.name x=(n1(x + w / 2.0)) y=(n1(y + 20.0)) text-anchor="middle" { (name(label)) }
        }
    }
}

/// The sketch: a frame, and what is drawn in it. `said` is its text.
fn sketch(said: &str, height: f64, inside: Markup) -> Markup {
    html! {
        svg.heatmap viewBox={ "0 0 " (WIDE) " " (n1(height)) } role="img" aria-label=(said) {
            rect.page x="0" y="0" width=(WIDE) height=(n1(height)) rx="12" {}
            (inside)
        }
    }
}

/// The names of the first elements of a list, for the text of a sketch.
fn first_names(names: &[&str]) -> String {
    names.iter().take(3).copied().collect::<Vec<_>>().join(", ")
}

/// The scale of the sketch of the clicks: down to where nearly all of them
/// are, or to the lowest element when no click has a place.
fn clicks_scale(r: &HeatmapRead<'_>) -> Scale {
    let below = depth(r.map);
    let elements = r.elements.iter().filter_map(|e| Some(e.at?.y));
    let places = elements.filter(|_| below.is_none()).chain(below);
    Scale::of(r.map.viewport, places)
}

/// The clicks on the sketch: a dot where people clicked, darker with more
/// clicks, with a ring where there were rage clicks.
fn clicks_sketch(path: &str, r: &HeatmapRead<'_>) -> Markup {
    let cols = openlens_engine::MAP_COLUMNS as f64;
    let scale = clicks_scale(r);
    let max = r.map.cells.iter().map(|c| c.2).max().unwrap_or(1).max(1) as f64;
    // Each place with clicks: where it is on the sketch, how many, how many
    // in rage.
    let drawn: Vec<(f64, f64, f64, i64)> = r
        .map
        .cells
        .iter()
        .map(|(col, line, n, rage)| {
            let x = (*col as f64 + 0.5) / cols * WIDE;
            let y = scale.line(*line);
            (x, y, *n as f64, *rage)
        })
        .filter(|(_, y, _, _)| *y <= scale.height)
        .collect();
    let at: Vec<(f64, f64)> = drawn.iter().map(|d| (d.0, d.1)).collect();
    let dots = html! {
        @for (x, y, n, _) in &drawn {
            circle.dot cx=(n1(*x)) cy=(n1(*y)) r="9" fill-opacity=(format!("{:.2}", 0.22 + 0.4 * n / max)) {}
        }
        @for (x, y, _, _) in drawn.iter().filter(|d| d.3 > 0) {
            circle class="dot rage" cx=(n1(*x)) cy=(n1(*y)) r="9" {}
        }
    };
    let names: Vec<&str> = r.elements.iter().map(|e| e.spot.label.as_str()).collect();
    let said = if names.is_empty() {
        format!("A sketch of {path}, where people click")
    } else {
        format!(
            "A sketch of {path}, where people click: most on {}",
            first_names(&names)
        )
    };
    sketch(&said, scale.height, boxes(r.elements, &scale, &at, dots))
}

/// The clicks without effect on the sketch: a dark dot on each element that
/// has a place, larger with more people.
fn dead_sketch(path: &str, r: &HeatmapRead<'_>, dead: &[DeadElement]) -> Markup {
    let placed = dead.iter().filter_map(|d| Some((d.at?, d.people)));
    let ys = r.elements.iter().filter_map(|e| Some(e.at?.y));
    let scale = Scale::of(r.map.viewport, ys.chain(placed.clone().map(|(at, _)| at.y)));
    let max = placed.clone().map(|(_, n)| n).max().unwrap_or(1).max(1) as f64;
    let dots = html! {
        @for (at, people) in placed {
            circle.dot.dead cx=(n1(at.x * WIDE)) cy=(n1(at.y as f64 * scale.down))
                r=(n1(8.0 + 14.0 * people as f64 / max)) {}
        }
    };
    let names: Vec<&str> = dead.iter().filter_map(|d| d.label.as_deref()).collect();
    let said = format!(
        "A sketch of {path}, clicks without effect: most on {}",
        first_names(&names)
    );
    sketch(&said, scale.height, boxes(r.elements, &scale, &[], dots))
}

/// How far the visits go: ten bands, darker where more of them pass.
fn far_sketch(path: &str, tenths: &[f64]) -> Markup {
    let high = 60.0;
    let end = tenths.last().copied().unwrap_or_default();
    let said = format!("A sketch of {path}: {} of visits reach its end", pct(end));
    let bands = html! {
        @for (i, share) in tenths.iter().enumerate() {
            @let foot = (i + 1) as f64 * high;
            rect.band x="0" y=(n1(foot - high)) width=(WIDE) height=(high) fill-opacity=(format!("{:.2}", 0.3 * share.clamp(0.0, 1.0))) {}
            line.edge x1="0" x2=(WIDE) y1=(n1(foot)) y2=(n1(foot)) {}
            text.share x=(WIDE - 16.0) y=(n1(foot - 12.0)) text-anchor="end" { (pct(*share)) }
        }
    };
    sketch(&said, high * tenths.len() as f64, bands)
}

/// A line of the list beside the sketch: a name, a number, and its bar.
fn heat_line(name: Markup, number: &str, share: f64) -> Markup {
    html! {
        li {
            span.heat-name { (name) }
            strong.num { (number) }
            (thin_bar(share, Tone::Use))
        }
    }
}

/// How many clicks the sketch leaves out, under its foot, when there are any.
fn lower(r: &HeatmapRead<'_>) -> Option<i64> {
    let scale = clicks_scale(r);
    let under = |c: &&(i64, i64, i64, i64)| scale.line(c.1) > scale.height;
    let n: i64 = r.map.cells.iter().filter(under).map(|c| c.2).sum();
    (n > 0).then_some(n)
}

/// The view of the clicks: its sketch, and the list of the elements.
fn clicks_view(path: &str, r: &HeatmapRead<'_>) -> (Markup, Markup) {
    if r.elements.is_empty() && r.map.cells.is_empty() {
        let none =
            html! { h2 { "Most clicked" } p { "Nobody clicked on this page in these days." } };
        return (html! {}, none);
    }
    let mut by_people: Vec<&Element> = r.elements.iter().collect();
    by_people.sort_by_key(|e| std::cmp::Reverse(e.people));
    let max = by_people.first().map_or(1, |e| e.people).max(1) as f64;
    let viewers = r.scroll.map(|s| s.people).filter(|n| *n > 0);
    let list = html! {
        h2 { "Most clicked" }
        @if let Some(top) = by_people.first() {
            p {
                @if let Some(n) = viewers.filter(|n| *n >= top.people) {
                    (compact(top.people)) " of the " (people(n)) " on this page clicked "
                } @else { (people(top.people)) " clicked " }
                b { (top.spot.label) } "."
            }
        }
        @if !by_people.is_empty() {
            ol.heat-list aria-label="Clicked elements, by the people who clicked them" {
                @for e in &by_people {
                    (heat_line(html! {
                        (e.spot.label)
                        @if e.spot.rage > 0 { " " span.muted.small { (compact(e.spot.rage)) " rage click" @if e.spot.rage != 1 { "s" } } }
                    }, &compact(e.people), e.people as f64 / max))
                }
            }
        }
        p.muted.small { (compact(r.map.clicks)) " clicks with a position." @if r.map.cells.iter().any(|c| c.3 > 0) { " A ring marks rage clicks." }
            @if let Some(n) = lower(r) { " " (compact(n)) " of them " (if n == 1 { "is" } else { "are" }) " further down the page than the sketch goes." }
        }
    };
    (clicks_sketch(path, r), list)
}

/// The view of the clicks without effect. It says the days and the
/// recordings it reads: they are not those of the page.
fn dead_view(p: &ProjectInfo<'_>, path: &str, r: &HeatmapRead<'_>) -> (Markup, Markup) {
    let title = html! { h2 { "Clicks without effect" } };
    let Some(d) = r.dead else {
        return (
            html! {},
            html! { (title) p { "The recordings could not be read." } },
        );
    };
    let from = html! {
        p.muted.small {
            "From " (compact(d.recordings as i64)) " recorded session" @if d.recordings != 1 { "s" }
            " of the last " (d.days) " days" @if d.capped { ", the most recent ones" } ", every role and device."
        }
    };
    let Some(all) = &d.elements else {
        let how = d.recordings == 0;
        return (
            html! {},
            html! {
                (title)
                p { (d.note) }
                @if how { p { "These clicks are read from recorded sessions. " a href={ "/p/" (p.id) "/replays" } { "Replays" } " says how to record them." } }
            },
        );
    };
    let Some(top) = all.first() else {
        let none = html! { (title) p { "Every click of these recordings had an effect." } (from) };
        return (html! {}, none);
    };
    let max = all.iter().map(|x| x.people).max().unwrap_or(1).max(1) as f64;
    let name = |x: &DeadElement| {
        x.label
            .clone()
            .unwrap_or_else(|| "An element without a name".to_owned())
    };
    let list = html! {
        (title)
        p { (people(top.people as i64)) " clicked " b { (name(top)) } ", and nothing happened." }
        ol.heat-list.heat-dead aria-label="Elements whose clicks did nothing, by the people who clicked them" {
            @for x in all {
                (heat_line(html! {
                    (name(x))
                    @if x.at.is_none() { " " span.muted.small { "Not on the sketch" } }
                }, &compact(x.people as i64), x.people as f64 / max))
            }
        }
        (from)
        (watch(p, all))
    };
    (dead_sketch(path, r, all), list)
}

/// The example sessions of these elements, to watch: at most 3, each once.
fn watch(p: &ProjectInfo<'_>, all: &[DeadElement]) -> Markup {
    let mut sessions: Vec<(&str, Option<&str>)> = Vec::new();
    for x in all {
        for s in &x.examples {
            if sessions.len() < 3 && !sessions.iter().any(|(known, _)| known == s) {
                sessions.push((s, x.label.as_deref()));
            }
        }
    }
    let href = |s: &str| format!("/p/{}/replays/{}", p.id, url_enc(s));
    html! {
        @match sessions.as_slice() {
            [] => {},
            [(only, _)] => a.btn href=(href(only)) { (icon("play")) "Watch 1 session" },
            many => details.heat-watch {
                summary.btn { (icon("play")) "Watch " (many.len()) " sessions" }
                ul { @for (i, (s, label)) in many.iter().enumerate() {
                    li { a href=(href(s)) { "Session " (i + 1) @if let Some(l) = label { ": " (l) } } }
                } }
            },
        }
    }
}

/// The view of how far the visits go.
fn far_view(path: &str, r: &HeatmapRead<'_>) -> (Markup, Markup) {
    let title = html! { h2 { "How far people go" } };
    let Some(s) = r.scroll else {
        return (
            html! {},
            html! { (title) p { "How far people go could not be read." } },
        );
    };
    let Some(end) = s.tenths.last() else {
        return (
            html! {},
            html! { (title) p { "No visit with a measured scroll in these days." } },
        );
    };
    let list = html! {
        (title)
        p { (pct(*end)) " of visits reach the end of the page." }
        ol.heat-list aria-label="The share of visits that reach each tenth of the page" {
            @for (i, share) in s.tenths.iter().enumerate() {
                (heat_line(html! { @if i + 1 == s.tenths.len() { "The end" } @else { ((i + 1) * 10) "% of the page" } }, &pct(*share), *share))
            }
        }
        p.muted.small { (compact(s.visits)) " visits measured, on every device." }
    };
    (far_sketch(path, &s.tenths), list)
}

/// A page's heatmap (#1439): a page picker, then one of three views, each a
/// sketch of the page beside the list that says the same.
pub fn heatmap(p: &ProjectInfo<'_>, v: &HeatmapView<'_>) -> Markup {
    let f = v.filters;
    let own = heatmap_own(v.path, v.mode);
    let read = v.read.as_ref().and_then(|r| r.as_ref().ok());
    let line = html! {
        @if v.path.is_empty() {
            "No page viewed in this period, " strong { (f.environment) } "."
        } @else {
            @if let Some(r) = read {
                @if let Some(s) = r.scroll { (people(s.people)) " on " }
                span.mono { (v.path) } ", " (days_read(r.days.0, r.days.1)) ", "
            } @else { span.mono { (v.path) } ", " }
            strong { (f.environment) }
        }
    };
    let head = PageHead {
        title: "Heatmap",
        about: Some(html! {
            "Where people click, and how far they go. The drawing is a sketch, not the page: a box is where people clicked an element, as wide as its name, and the darker a dot, the more clicks. "
            "Clicks from every screen width are drawn together at the median width. Above about 2,000 active people a day, the places come from a sample of the sessions."
        }),
        line,
        actions: html! {},
    };
    layout_in(
        "Heatmap",
        Some(p),
        crate::components::context_bar_kept(p.id, v.bar, f, "/heatmap", &own, true),
        html! {
            (page_head(&head))
            div.heat-top {
                form.heat-pick method="get" action={ "/p/" (p.id) "/heatmap" } aria-label="Pick a page" data-autosubmit {
                    (page_picker(v))
                    @if v.mode != "clicks" { input type="hidden" name="mode" value=(v.mode); }
                    @for (k, x) in crate::components::kept_filters(f, crate::components::Ctx::Env, &[("env", &f.environment)]) {
                        input type="hidden" name=(k) value=(x);
                    }
                    button.btn type="submit" { "Show" }
                }
                @if !v.path.is_empty() { (views(p, v)) }
            }
            @match &v.read {
                // The Heatmap tab with no page view yet (#592): say so, no error.
                None => section.card.empty.heat-empty {
                    (crate::tables::empty_art())
                    div {
                        h2 { "No page to draw yet" }
                        p.muted { "The heatmap opens on the most viewed page once page views arrive. " a href={ "/p/" (p.id) "/pages" } { "Pages" } " lists every page with its own heatmap." }
                    }
                },
                Some(Err(why)) => p.alert role="alert" { (why) },
                Some(Ok(r)) => (drawn(p, v, r)),
            }
        },
    )
}

/// The pages to pick from, the most viewed first, and the one drawn when it
/// is not among them.
fn page_picker(v: &HeatmapView<'_>) -> Markup {
    let known = v.pages.iter().any(|pg| pg.path == v.path);
    html! {
        select name="path" required aria-label="Page" {
            @if v.path.is_empty() { option value="" selected { "No page yet" } }
            @else if !known { option value=(v.path) selected { (v.path) } }
            @for pg in v.pages { option value=(pg.path) selected[pg.path == v.path] { (pg.path) } }
        }
    }
}

/// The three views as links, the filters kept.
fn views(p: &ProjectInfo<'_>, v: &HeatmapView<'_>) -> Markup {
    let base = heatmap_href(p.id, v.path, v.filters);
    let hrefs = VIEWS.map(|(k, _)| match k {
        "clicks" => base.clone(),
        k => format!("{base}&mode={k}"),
    });
    let all: Vec<Choice<'_>> = VIEWS
        .iter()
        .zip(&hrefs)
        .map(|((k, label), href)| Choice {
            label,
            count: None,
            href,
            on: *k == v.mode,
        })
        .collect();
    segmented("What to show", &all)
}

/// The view asked for: the sketch, then the list.
fn drawn(p: &ProjectInfo<'_>, v: &HeatmapView<'_>, r: &HeatmapRead<'_>) -> Markup {
    let (sketch, list) = match v.mode {
        "rage" => dead_view(p, v.path, r),
        "scroll" => far_view(v.path, r),
        _ => clicks_view(v.path, r),
    };
    html! {
        div.heat-view {
            @if !sketch.0.is_empty() { section.card.heat-sketch aria-label="Sketch of the page" { (sketch) } }
            section.card.heat-side {
                (list)
                @if let Some(href) = v.overlay { a.btn.ghost href=(href) { "See it on the real page" } }
            }
        }
        @if v.overlay.is_none() {
            p.muted.small.no-replay { (icon("play")) " No recorded visit of this page in this period: with session replays on, the map is also drawn over the page as it was recorded." }
        }
    }
}

/// Where the heatmap of `path` is drawn over a recorded visit, with the
/// filters of the map.
pub fn heatmap_overlay_href(pid: &str, path: &str, f: &Filters) -> String {
    crate::explore::filtered_href(pid, "/heatmap/overlay", f, &[("path", path)])
}

/// The heatmap drawn over a recorded visit of the page (player page).
pub fn heatmap_overlay(p: &ProjectInfo<'_>, path: &str, session: &str, f: &Filters) -> Markup {
    layout(
        "Heatmap",
        Some(p),
        html! {
            (page_head(&PageHead {
                title: "Heatmap",
                about: Some(html! { "The clicks, drawn over a recorded visit of this page. Text is masked as it was recorded." }),
                line: html! { span.mono { (path) } ", " strong { (f.environment) } },
                actions: html! { a.btn href=(heatmap_href(p.id, path, f)) { "Back to the sketch" } },
            }))
            link rel="stylesheet" href=(crate::player_css_href());
            section.card.wide {
                div #ol-player
                    data-src={ "/p/" (p.id) "/replays/" (url_enc(session)) "/events.json" }
                    data-heatmap=(crate::explore::filtered_href(p.id, "/heatmap.json", f, &[("path", path)]))
                    data-path=(path) {
                    p.muted { "Loading the page…" }
                }
            }
            script src=(crate::player_js_src()) defer {}
        },
    )
}
