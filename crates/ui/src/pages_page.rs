//! The Pages page.

use super::*;
use crate::tables::Col;

/// Friction groups listed on the Pages page, the most widespread first.
const STRUGGLE_ROWS: usize = 8;

/// Per-page hotspots (#548: one table): views as a bar, scroll depth, the
/// most clicked element, rage clicks, the Web Vitals measured on the page
/// (`vitals`: the vitals report, whose worst pages carry a p75 per page)
/// and a link to the page's heatmap, under the Web Vitals of the whole
/// site (the board's card until #620; none when they could not be read)
/// and where people struggle
/// (`struggle`: `frictions.list` over its longest window, #1062; none
/// when the recordings could not be read), then the searches with no
/// result and the help asked for (`searches`, #1104), when there are any.
pub fn pages(
    p: &ProjectInfo<'_>,
    b: &Board,
    list: &[openlens_engine::PageStats],
    vitals: Option<&[openlens_engine::VitalReport]>,
    struggle: Option<&openlens_engine::commands::frictions::Frictions>,
    searches: Option<&openlens_engine::searches::Searches>,
    f: &Filters,
) -> Markup {
    let max = list.iter().map(|x| x.views).max().unwrap_or(1).max(1) as f64;
    let read = vitals.unwrap_or_default();
    let page_vitals = |path: &str| -> Vec<&openlens_engine::PageVital> {
        read.iter()
            .flat_map(|r| r.worst_pages.iter())
            .filter(|v| v.path == path)
            .collect()
    };
    // Where the slow first bytes of each page went (#971).
    let page_ttfb = |path: &str| -> Option<&openlens_engine::ttfb::PageTtfb> {
        read.iter()
            .filter_map(|r| r.ttfb.as_ref())
            .flat_map(|t| t.pages.iter())
            .find(|t| t.path == path)
    };
    // A column empty on every row is left out (no scroll or click
    // tracking received yet), and one line under the table says why.
    let scroll = list.iter().any(|pg| pg.median_scroll >= 0.0);
    let clicks = list.iter().any(|pg| !pg.hotspots.is_empty());
    let measured = list
        .iter()
        .any(|pg| !page_vitals(&pg.path).is_empty() || page_ttfb(&pg.path).is_some());
    let mut cols = vec![
        Col::Shown("Page"),
        Col::Shown("Views"),
        Col::Num("All visitors"),
    ];
    if scroll {
        cols.extend([Col::Num("Reach half"), Col::Num("Reach the end")]);
    }
    if clicks {
        cols.extend([Col::Shown("Most clicked"), Col::Num("Rage clicks")]);
    }
    if measured {
        cols.push(Col::Shown("Web Vitals"));
    }
    cols.push(Col::Hidden("Heatmap"));
    let missing: Vec<&str> = [(scroll, "scroll depth"), (clicks, "clicks")]
        .into_iter()
        .filter_map(|(seen, what)| (!seen).then_some(what))
        .collect();
    layout_in(
        "Pages",
        Some(p),
        context_bar(p.id, b, f, "/pages", false),
        html! {
            div.heading { div { h1 { "Pages" } p.muted { "How far people scroll, what they click, where they get frustrated. Last 30 days; Web Vitals: p75 over 7 days, on the pages with the most slow measurements." } } }
            (crate::vitals::web_vitals(p.id, f, vitals))
            (crate::struggle::section(
                p.id,
                openlens_engine::frictions::MAX_DAYS,
                struggle.map(|x| (x.groups.as_slice(), x.sample.kept)),
                STRUGGLE_ROWS,
                &format!("No recorded session in the last {} days: with session replay on, this shows where people struggle.", openlens_engine::frictions::MAX_DAYS),
            ))
            @if let Some(x) = searches { (crate::searches::section(x, true, &f.tz)) }
            @if list.is_empty() {
                @let install = format!("/p/{}/settings/install", p.id);
                (empty_state("route", "No page views yet: they arrive as soon as the SDK runs on a page.", Some(("Check the install", install.as_str()))))
            } @else {
                (crate::tables::TableCard {
                    label: "Pages",
                    head: html! {},
                    cols: &cols,
                    body: html! { @for pg in list {
                        @let rage: i64 = pg.hotspots.iter().map(|h| h.rage).sum();
                        tr {
                            (crate::tables::path_cell(Some(&pg.path)))
                            td.views { (crate::board::bar_with(pg.views as f64 / max, &compact(pg.views))) }
                            td.num { (compact(pg.all_visitors)) }
                            @if scroll && pg.median_scroll >= 0.0 {
                                td.num { (pct(pg.reach_half)) }
                                td.num { (pct(pg.reach_end)) }
                            } @else if scroll {
                                td.num.muted { "—" }
                                td.num.muted { "—" }
                            }
                            @if clicks {
                            td { @match pg.hotspots.first() {
                                Some(h) => { (h.label) " " span.muted { "(" (compact(h.clicks)) ")" } },
                                None => span.muted { "—" },
                            } }
                            td.num { @if rage > 0 { span.status.bad { (icon("alert")) (compact(rage)) } } @else { span.muted { "0" } } }
                            }
                            @if measured {
                            td.vitals { @let vs = page_vitals(&pg.path);
                                @let slow_ttfb = page_ttfb(&pg.path);
                                @if vs.is_empty() && slow_ttfb.is_none() { span.muted { "—" } }
                                @for v in vs {
                                    span class={ "vital " (match v.rating { "good" => "good", "poor" => "bad", _ => "warn" }) } title={ (v.samples) " measurements" } {
                                        (v.name) " " (openlens_engine::vitals::show(&v.name, v.p75))
                                    }
                                    " "
                                }
                                @if let Some((t, part)) = slow_ttfb.and_then(|t| Some((t, t.breakdown.leading()?))) {
                                    span.small.muted title=(t.sentence()) {
                                        "Slow first byte: " (openlens_engine::ttfb::short(part))
                                    }
                                }
                            }
                            }
                            td { a.btn.sm href=(heatmap_href(p.id, &pg.path, f)) { (icon("spark")) "Heatmap" } }
                        }
                    } },
                    foot: html! {
                        @if !missing.is_empty() {
                            // The pager's bar: a muted line under the table.
                            p.pager { "No " (missing.join(" or ")) " received yet; the browser SDK's auto-capture sends them." }
                        }
                    },
                }
                .render())
            }
        },
    )
}
