//! The Pages page (#548, #1392): one line per page, which opens in place on
//! its details and leads to its heatmap.

use super::*;
use crate::draw::Tone;
use crate::list_cells::{
    Column, and_list, bar_cell, days_line, fold, names, said_cell, search_box,
};
use crate::rows::{Choice, ListLine, choice_menu, code_title, list_line, show_more};
use openlens_engine::PageStats;

/// Friction groups listed on the Pages page, the most widespread first.
const STRUGGLE_ROWS: usize = 8;

/// The orders of the list: their name in the address, and in words.
const ORDERS: [(&str, &str); 3] = [
    ("people", "Most people first"),
    ("views", "Most views first"),
    ("path", "By address"),
];

const WITHOUT: Column<'static> = ("Clicks without effect", true);
const FAST: Column<'static> = ("Fast visits", false);

/// Pages more that *Show more* asks for, and the most one read gives.
const MORE: usize = 25;
const MOST: usize = 100;

/// What the Pages page shows.
#[derive(Default)]
pub struct PagesView<'a> {
    /// The days read.
    pub days: Days,
    /// The pages, in the order asked for.
    pub list: &'a [PageStats],
    /// How many there are in all.
    pub total: i64,
    /// The address searched.
    pub search: &'a str,
    /// The order: `people`, `views` or `path`.
    pub sort: &'a str,
    /// Recordings not read yet: no page counts them.
    pub unread: usize,
    /// The recordings could not be read.
    pub recordings_failed: bool,
    /// The vitals report; none when it could not be read.
    pub vitals: Option<&'a [openlens_engine::VitalReport]>,
    /// Where people struggle, over its longest window (#1062); none when the
    /// recordings could not be read.
    pub struggle: Option<&'a openlens_engine::commands::frictions::Frictions>,
    /// The searches without a result and the help asked for (#1104).
    pub searches: Option<&'a openlens_engine::searches::Searches>,
}

/// The two pages with the largest share of recorded sessions with a click
/// without effect. One that equals the next is not named: nothing would say
/// why it and not the other.
fn most_without_effect(list: &[PageStats]) -> Vec<(&PageStats, usize, usize)> {
    let share = |x: &(&PageStats, usize, usize)| x.1 as f64 / x.2.max(1) as f64;
    let mut all: Vec<_> = list
        .iter()
        .filter_map(|p| {
            p.recorded
                .as_ref()
                .map(|r| (p, r.without_effect, r.sessions))
        })
        .filter(|(_, without, _)| *without > 0)
        .collect();
    all.sort_by(|a, b| share(b).total_cmp(&share(a)));
    let keep = [2, 1]
        .into_iter()
        .find(|n| match (all.get(n - 1), all.get(*n)) {
            (Some(last), Some(next)) => share(last) > share(next),
            (Some(_), None) => true,
            _ => false,
        });
    all.truncate(keep.unwrap_or(0));
    all
}

/// The page's address with this order, and as many lines.
fn href(pid: &str, f: &Filters, v: &PagesView<'_>, sort: &str, limit: Option<usize>) -> String {
    let limit = limit.map(|n| n.to_string());
    let page: Vec<(&str, &str)> = [
        ("search", (!v.search.is_empty()).then_some(v.search)),
        ("sort", (sort != ORDERS[0].0).then_some(sort)),
        ("limit", limit.as_deref()),
    ]
    .into_iter()
    .filter_map(|(k, x)| Some((k, x?)))
    .collect();
    crate::explore::filtered_href(pid, "/pages", f, &page)
}

/// The pages people open, with how far they read and where they click for
/// nothing.
pub fn pages(p: &ProjectInfo<'_>, b: &Board, f: &Filters, v: &PagesView<'_>) -> Markup {
    let own: Vec<(&str, &str)> = [("search", v.search), ("sort", v.sort)]
        .into_iter()
        .filter(|(k, x)| !x.is_empty() && (*k != "sort" || *x != ORDERS[0].0))
        .collect();
    let worst = most_without_effect(v.list);
    let named: Vec<Markup> = worst
        .iter()
        .map(|(p, _, _)| html! { code { (p.path) } })
        .collect();
    let orders = ORDERS.map(|(sort, label)| (sort, label, href(p.id, f, v, sort, None)));
    let orders: Vec<Choice<'_>> = orders
        .iter()
        .map(|(sort, label, href)| Choice {
            label,
            count: None,
            href,
            on: v.sort == *sort,
        })
        .collect();
    let kept: Vec<(&str, &str)> = own.iter().filter(|(k, _)| *k == "sort").copied().collect();
    let total = usize::try_from(v.total).unwrap_or_default();
    let max = v.list.iter().map(|x| x.all_visitors).max().unwrap_or(1);
    let missing: Vec<&str> = [
        (
            v.list.iter().any(|x| x.median_scroll >= 0.0),
            "scroll depth",
        ),
        (v.list.iter().any(|x| !x.hotspots.is_empty()), "clicks"),
    ]
    .into_iter()
    .filter_map(|(seen, what)| (!seen).then_some(what))
    .collect();
    let days = openlens_engine::frictions::MAX_DAYS;
    layout_in(
        "Pages",
        Some(p),
        crate::components::context_bar_kept(p.id, b, f, "/pages", &own, true),
        html! {
            (page_head(&PageHead {
                title: "Pages",
                about: Some(html! { "The pages people open, with how far they read and where they click for nothing." }),
                line: html! {
                    @if total > 0 { (shown_of(v.list.len(), total, if total == 1 { "page" } else { "pages" }, "")) ", " }
                    (days_line(|f| href(p.id, f, v, v.sort, None), f, &v.days))
                },
                actions: html! {},
            }))
            section.card {
                div.title-row {
                    h2 { "All pages" }
                    (crate::glossary::bubble("pages-list", "this list", html! {
                        "People: everyone who opened the page, logged in or not. Clicks without effect: the recorded sessions where nothing changed after a click on the page; sessions that were not recorded are not counted. Fast visits: loads fast, reacts fast and stays still, of the visits that sent a measure."
                    }))
                }
                @if !worst.is_empty() {
                    (list_sentence(html! {
                        (and_list(&named))
                        @if worst.len() == 1 { " has" } @else { " have" }
                        " the largest share of recorded sessions with a click without effect: "
                        @for (i, (_, without, of)) in worst.iter().enumerate() {
                            @if i > 0 { ", then " }
                            (without) " of " (of)
                        }
                        "."
                    }))
                }
                @if v.recordings_failed { p.alert role="alert" { "The recordings could not be read now, so clicks without effect are missing." } }
                @else if v.unread > 0 { p.muted.small { (compact(v.unread as i64)) (if v.unread == 1 { " recording is" } else { " recordings are" }) " not read yet and not counted." } }
                div.list-head {
                    (search_box(&format!("/p/{}/pages", p.id), "search", "Find a page", v.search, f, &kept))
                    (choice_menu("pages-order", "Order", &orders))
                }
                @if v.list.is_empty() && !v.search.is_empty() {
                    p.muted { "No page viewed in this period has “" (v.search) "” in its address." }
                } @else if v.list.is_empty() {
                    @let install = format!("/p/{}/settings/install", p.id);
                    (empty_state("route", "No page view in this period. They arrive as soon as the SDK runs on a page.", Some(("Check the install", install.as_str()))))
                } @else {
                    (names("Page", &[("People", true), WITHOUT, FAST]))
                    @for x in v.list { (line(p.id, f, v, x, max)) }
                    @if !missing.is_empty() { p.muted.small { "No " (missing.join(" or ")) " received yet; the browser SDK's auto-capture sends them." } }
                    @if v.list.len() < total && v.list.len() < MOST {
                        (show_more(&href(p.id, f, v, v.sort, Some((v.list.len() + MORE).min(MOST))), "Show more"))
                    } @else if v.list.len() < total {
                        p.muted.small { "The first " (MOST) " are shown. Search to find another one." }
                    }
                }
            }
            (fold("Speed", "Web Vitals of these pages, last 7 days", crate::vitals::web_vitals(p.id, f, v.vitals), v.vitals.is_none()))
            (fold("Struggle", "from recorded sessions", crate::struggle::section(
                p.id,
                days,
                v.struggle.map(|x| (x.groups.as_slice(), x.sample.kept)),
                STRUGGLE_ROWS,
                &format!("No recorded session in the last {days} days: with session replay on, this shows where people struggle."),
            ), v.struggle.is_none()))
            @if let Some(x) = v.searches.filter(|x| !x.is_empty()) {
                (fold("Searches and help", "", crate::searches::section(x, true, &f.tz), false))
            }
        },
    )
}

/// One page: its line, then what it opens on.
fn line(pid: &str, f: &Filters, v: &PagesView<'_>, x: &PageStats, max: i64) -> Markup {
    let reach = (x.median_scroll >= 0.0).then(|| format!("{} reach the end", pct(x.reach_end)));
    let feature = x.feature.clone();
    let note: Vec<String> = [feature, reach].into_iter().flatten().collect();
    let vitals: Vec<_> = v
        .vitals
        .unwrap_or_default()
        .iter()
        .flat_map(|r| r.worst_pages.iter())
        .filter(|m| m.path == x.path)
        .collect();
    // Where the slow first bytes of the page went (#971).
    let ttfb = v
        .vitals
        .unwrap_or_default()
        .iter()
        .filter_map(|r| r.ttfb.as_ref())
        .flat_map(|t| t.pages.iter())
        .find(|t| t.path == x.path)
        .and_then(|t| Some((t, t.breakdown.leading()?)));
    let rage: i64 = x.hotspots.iter().map(|h| h.rage).sum();
    let mut facts = vec![("Views", html! { (compact(x.views)) })];
    if x.median_scroll >= 0.0 {
        facts.push((
            "Read",
            html! { (pct(x.reach_half)) " reach half of the page, " (pct(x.reach_end)) " the end" },
        ));
    }
    if let Some(h) = x.hotspots.first() {
        facts.push((
            "Most clicked",
            html! { (h.label) " (" (compact(h.clicks)) ")" },
        ));
        facts.push(("Rage clicks", html! { (compact(rage)) }));
    }
    if let Some(m) = &x.fast {
        facts.push((
            "Fast visits",
            html! { (compact(m.good)) " of the " (compact(m.visits)) " that sent a measure" },
        ));
    }
    if !vitals.is_empty() || ttfb.is_some() {
        facts.push(("Web Vitals, last 7 days", html! {
            @for m in vitals {
                span class={ "vital " (match m.rating { "good" => "good", "poor" => "bad", _ => "warn" }) } title={ (m.samples) " measurements" } {
                    (m.name) " " (openlens_engine::vitals::show(&m.name, m.p75))
                }
                " "
            }
            @if let Some((t, part)) = ttfb {
                span.small.muted title=(t.sentence()) { "Slow first byte: " (openlens_engine::ttfb::short(part)) }
            }
        }));
    }
    list_line(&ListLine {
        id: None,
        cells: html! {
            (code_title(&x.path, &note.join(". ")))
            (bar_cell("People", &compact(x.all_visitors), x.all_visitors as f64 / max.max(1) as f64, Tone::Use))
            (said_cell(WITHOUT, html! {
                @match &x.recorded {
                    Some(r) => { span.fc-words { "Clicks without effect " } "in " strong.num { (r.without_effect) } " of " (r.sessions) (if r.sessions == 1 { " session" } else { " sessions" }) },
                    None => span.muted { span.fc-words { "Clicks: " } "Not recorded" },
                }
            }))
            (said_cell(FAST, html! {
                @match x.fast.as_ref().and_then(|m| m.share) {
                    Some(share) => { span.num { (pct(share)) } span.fc-words.muted { " fast" } },
                    None => span.muted { span.fc-words { "Speed: " } "Not measured" },
                }
            }))
        },
        facts,
        actions: html! { a.btn.sm href=(heatmap_href(pid, &x.path, f)) { (icon("spark")) "Heatmap" } },
        open: false,
    })
}
