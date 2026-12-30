//! The Pages page (#1392).

#![allow(clippy::unwrap_used)]

use super::*;
use openlens_engine::page_speed::RecordedPage;
use openlens_engine::{Hotspot, PageStats};

fn page(path: &str, people: i64, recorded: Option<(usize, usize)>) -> PageStats {
    PageStats {
        path: path.into(),
        views: people * 2,
        all_visitors: people,
        median_scroll: 60.0,
        reach_half: 0.6,
        reach_end: 0.2,
        recorded: recorded.map(|(without_effect, sessions)| RecordedPage {
            sessions,
            without_effect,
        }),
        ..PageStats::default()
    }
}

fn of(f: &Filters, view: &PagesView<'_>) -> String {
    let p = ProjectInfo {
        id: "d",
        name: "demo",
        key: "k",
    };
    let html = pages(&p, &Board::default(), f, view).into_string();
    assert!(!html.contains("style="), "inline style");
    html
}

fn list(list: &[PageStats]) -> String {
    let view = PagesView {
        list,
        total: list.len() as i64,
        sort: "people",
        vitals: Some(&[]),
        ..PagesView::default()
    };
    of(&Filters::default(), &view)
}

/// The part of `html` from `from` to the next `to`.
fn part<'a>(html: &'a str, from: &str, to: &str) -> &'a str {
    let s = &html[html.find(from).unwrap()..];
    &s[..s.find(to).unwrap()]
}

/// The widths of the bars of the lines, in the order of the page.
fn widths(html: &str) -> Vec<f64> {
    html.split(r#"<rect class="on" width=""#)
        .skip(1)
        .filter_map(|r| r.split('%').next()?.parse().ok())
        .collect()
}

#[test]
fn each_line_leads_to_its_heatmap_and_more_people_draw_a_wider_bar() {
    let all = [page("/pricing", 500, None), page("/docs/a b", 50, None)];
    let html = list(&all);
    for x in &all {
        let href = heatmap_href("d", &x.path, &Filters::default());
        let href = format!("href=\"{}\"", href.replace('&', "&amp;"));
        assert_eq!(html.matches(&href).count(), 1, "{href}");
    }
    let w = widths(&html);
    assert_eq!(w.len(), all.len());
    assert!(w[0] > w[1], "{w:?}");
}

/// Clicks without effect come from recordings: they are sessions, and a page
/// nobody recorded is not a page without any.
#[test]
fn clicks_without_effect_count_sessions_and_never_people() {
    let html = list(&[page("/a", 9, Some((1, 4))), page("/b", 9, None)]);
    let cells: Vec<&str> = html
        .split("Clicks without effect: </span>")
        .skip(1)
        .collect();
    let cell = |i: usize| cells[i].split("Fast visits").next().unwrap();
    assert!(cell(0).contains("of 4 sessions") && !cell(0).contains("people"));
    assert!(cell(1).contains("Not recorded"), "{}", cell(1));
}

/// The sentence names two pages at most, by their share; a tie at the end of
/// it is not cut in two.
#[test]
fn the_sentence_names_the_largest_shares_and_no_tie() {
    let named = |shares: &[(usize, usize)]| {
        let all: Vec<PageStats> = shares
            .iter()
            .enumerate()
            .map(|(i, s)| page(&format!("/p{i}"), 10, Some(*s)))
            .collect();
        let html = list(&all);
        if !html.contains("list-sentence") {
            return Vec::new();
        }
        let said = part(&html, "list-sentence", "</p>").to_owned();
        (0..shares.len())
            .filter(|i| said.contains(&format!("/p{i}<")))
            .collect::<Vec<_>>()
    };
    // Few sessions with a high share come before many with a low one.
    assert_eq!(named(&[(10, 100), (3, 4), (2, 4)]), [1, 2]);
    assert_eq!(named(&[(3, 4), (1, 4), (1, 4)]), [0]);
    assert_eq!(named(&[(1, 4), (1, 4), (1, 4)]), [0usize; 0]);
    assert_eq!(named(&[(0, 4), (0, 9)]), [0usize; 0]);
}

/// What was never received is said once, and is not a zero.
#[test]
fn a_page_without_scroll_nor_click_says_no_zero() {
    let mut bare = page("/pricing", 10, None);
    bare.median_scroll = -1.0;
    let html = list(&[bare.clone()]);
    assert!(html.contains("No scroll depth or clicks received yet"));
    assert!(!html.contains("reach the end") && !html.contains("Rage clicks"));
    assert!(html.contains("Not measured"));
    let mut full = page("/docs", 5, None);
    full.hotspots = vec![Hotspot {
        label: "Buy".into(),
        feature: None,
        clicks: 3,
        rage: 1,
    }];
    let html = list(&[bare, full]);
    assert!(!html.contains("received yet") && html.contains("reach the end"));
    assert_eq!(html.matches("<dt>Rage clicks</dt>").count(), 1, "{html}");
}

/// The search, the order and *Show more* each keep what the others chose.
#[test]
fn the_search_the_order_and_more_keep_each_other() {
    let all = [page("/a", 3, None)];
    let f = Filters {
        environment: "staging".into(),
        window: openlens_engine::Window::Whole { days: 7 },
        ..Filters::default()
    };
    let html = of(
        &f,
        &PagesView {
            list: &all,
            total: 40,
            search: "a&b",
            sort: "views",
            vitals: Some(&[]),
            ..PagesView::default()
        },
    );
    let form = part(&html, "role=\"search\"", "</form>");
    for field in [
        r#"name="env" value="staging""#,
        r#"name="window" value="7d""#,
        r#"name="sort" value="views""#,
        r#"value="a&amp;b""#,
    ] {
        assert!(form.contains(field), "{field}: {form}");
    }
    let orders = part(&html, "aria-label=\"Order\"", "</nav>");
    assert_eq!(orders.matches("search=a%26b").count(), 3, "{orders}");
    assert_eq!(orders.matches("aria-current").count(), 1);
    let more = part(&html, "class=\"show-more\"", "</p>");
    for kept in [
        "search=a%26b",
        "sort=views",
        "limit=",
        "env=staging",
        "window=7d",
    ] {
        assert!(more.contains(kept), "{kept}: {more}");
    }
    assert!(!list(&all).contains("show-more"));
}

/// A Web Vital as the engine reports it.
fn vital(name: &'static str, p75: f64, rating: &'static str) -> openlens_engine::VitalReport {
    openlens_engine::VitalReport {
        name,
        title: name,
        feels: "",
        unit: "ms",
        good: 2500.0,
        poor: 4000.0,
        p75: Some(p75),
        rating,
        samples: 121,
        worst_pages: vec![],
        heaviest_part: None,
        elements: vec![],
        devices: vec![],
        where_time_goes: None,
        causes: vec![],
        actions: vec!["Make the hero image smaller"],
        ttfb: None,
    }
}

/// The Web Vitals are folded on this page (#620, #1392), and open when they
/// could not be read.
#[test]
fn the_page_keeps_the_web_vitals_folded() {
    let card = |vitals: Option<&[openlens_engine::VitalReport]>| {
        let view = PagesView {
            vitals,
            ..PagesView::default()
        };
        let html = of(&Filters::default(), &view);
        let fold = &html[..html.find("Web Vitals of these pages, last 7 days").unwrap()];
        let open = fold[fold.rfind("<details").unwrap()..].contains(" open");
        (open, part(&html, r#"id="wv-h""#, "</section>").to_owned())
    };
    let vitals = [vital("LCP", 4800.0, "poor"), vital("INP", 120.0, "good")];
    let (open, html) = card(Some(&vitals));
    assert!(
        !open && html.contains("LCP") && html.contains("INP"),
        "{html}"
    );
    assert_eq!(html.matches("Why and what to do").count(), 1, "{html}");
    assert!(html.contains("Make the hero image smaller"), "{html}");
    // One measurement: rated by the published limits like the others, with
    // its count (D-253), and the part that weighs most in numbers.
    let mut once = vital("LCP", 4800.0, "poor");
    once.samples = 1;
    once.heaviest_part = Some(openlens_engine::vitals::HeaviestPart {
        part: "load_time",
        label: "load time",
        share: 0.72,
        samples: 1,
        pages: 0,
        check: "heavy",
    });
    let (_, html) = card(Some(&[once]));
    assert!(html.contains("1 sample<") && html.contains("Why and what to do"));
    assert!(html.contains("72%") && html.contains("load time"), "{html}");
    let (open, html) = card(Some(&[]));
    assert!(!open && html.contains("No measurements yet"), "{html}");
    assert!(card(None).0, "what could not be read is not hidden");
}
