//! The Behaviour screens (#548): Breakdown, Pages, Heatmap, Forms and
//! Feature flow.

#![allow(clippy::unwrap_used)]

use super::*;
use openlens_engine::{BreakdownRow, ClickMap, Hotspot, PageStats};

fn demo() -> ProjectInfo<'static> {
    ProjectInfo {
        id: "d",
        name: "demo",
        key: "k",
    }
}

/// The widths of the bar cells' filled parts, in page order.
fn bar_widths(html: &str) -> Vec<f64> {
    let tag = "class=\"fg\" width=\"";
    html.match_indices(tag)
        .map(|(i, _)| {
            let s = &html[i + tag.len()..];
            s[..s.find('"').unwrap()].parse().unwrap()
        })
        .collect()
}

/// The part of `html` from `from` to the next `to`.
fn part<'a>(html: &'a str, from: &str, to: &str) -> &'a str {
    let s = &html[html.find(from).unwrap()..];
    &s[..s.find(to).unwrap()]
}

fn row(value: &str, users: i64) -> BreakdownRow {
    BreakdownRow {
        value: Some(value.into()),
        users,
        all_visitors: users * 4,
        sessions: users,
        events: users * 3,
        tasks: 0,
        errors: 0,
    }
}

fn page(path: &str, views: i64, hotspots: Vec<Hotspot>) -> PageStats {
    PageStats {
        path: path.into(),
        views,
        all_visitors: views / 2,
        median_scroll: 60.0,
        reach_half: 0.6,
        reach_end: 0.2,
        hotspots,
        ..PageStats::default()
    }
}

fn hot(label: &str, clicks: i64, rage: i64) -> Hotspot {
    Hotspot {
        label: label.into(),
        feature: None,
        clicks,
        rage,
    }
}

/// The forms of the filter bar: the environment, "Filters", and the phone's.
fn bar_forms(html: &str) -> [String; 3] {
    ["Environment", "Role, release and team", "Filters"].map(|label| {
        let form = crate::components::tests::pop_form(html, label);
        assert!(!form.is_empty(), "no form {label}: {html}");
        form
    })
}

fn clean(html: &str) {
    assert!(!html.contains("style="), "inline style");
    // Only the first-party enhancements: the Ctrl K palette (#1028 B3),
    // the filters and the toasts (B4), D-136.
    let rest = crate::palette_script::without_palette(html);
    assert!(!rest.contains("<script"), "script");
}

#[test]
fn breakdown_tabs_mark_exactly_one_current_tab_and_keep_the_filters() {
    let f = Filters {
        environment: "staging".into(),
        role: Some("admin".into()),
        release: Some("v2".into()),
        internal: true,
        ..Filters::default()
    };
    let rows = [row("pro", 100), row("free", 25)];
    let html = breakdown(&demo(), &Board::default(), &f, "plan", &rows).into_string();
    clean(&html);
    let nav = part(&html, "aria-label=\"Dimension\"", "</nav>");
    assert_eq!(nav.matches("<a ").count(), BREAKDOWNS.len());
    assert_eq!(nav.matches("aria-current=\"page\"").count(), 1);
    let current = part(nav, "by=plan", "</a>");
    assert!(current.contains("aria-current=\"page\""), "{current}");
    for (i, _) in nav.match_indices("href=\"") {
        let href = &nav[i..i + nav[i + 6..].find('"').unwrap() + 6];
        for kept in ["env=staging", "role=admin", "release=v2", "internal=1"] {
            assert!(href.contains(kept), "{href} drops {kept}");
        }
    }
    // Users and all visitors side by side (#1168).
    assert!(
        html.contains("All visitors") && html.contains(">400<"),
        "{html}"
    );
    // The bigger row has the wider bar.
    let w = bar_widths(&html);
    assert_eq!(w.len(), rows.len());
    assert!(w[0] > w[1], "{w:?}");
}

#[test]
fn pages_rows_link_to_their_heatmap_and_more_views_draw_a_wider_bar() {
    let list = [page("/pricing", 500, vec![]), page("/docs/a b", 50, vec![])];
    let html = pages(
        &demo(),
        &Board::default(),
        &list,
        Some(&[]),
        None,
        None,
        &Filters::default(),
    )
    .into_string();
    clean(&html);
    for pg in &list {
        let href = crate::heatmap::heatmap_href("d", &pg.path, &Filters::default());
        let href = format!("href=\"{}\"", href.replace('&', "&amp;"));
        assert_eq!(html.matches(&href).count(), 1, "{href}");
    }
    let w = bar_widths(&html);
    assert_eq!(w.len(), list.len());
    assert!(w[0] > w[1], "{w:?}");
}

#[test]
fn a_heatmap_without_recording_ranks_the_labels_in_click_order() {
    let list = [page(
        "/pricing",
        10,
        vec![hot("Save", 3, 0), hot("Buy", 9, 2), hot("Help", 5, 0)],
    )];
    let map = ClickMap {
        path: "/pricing".into(),
        cells: vec![(10, 4, 9, 2), (20, 8, 3, 0)],
        clicks: 12,
        viewport: 1280,
    };
    let (bar, filters) = (Board::default(), Filters::default());
    let view = |mode| HeatmapView {
        mode,
        pages: &list,
        bar: &bar,
        filters: &filters,
    };
    let html = heatmap(&demo(), &map, None, &view("clicks")).into_string();
    clean(&html);
    let ranked = part(&html, "class=\"ranked-bars\"", "</ol>");
    let at = |l: &str| ranked.find(&format!(">{l}<")).unwrap();
    assert!(
        at("Buy") < at("Help") && at("Help") < at("Save"),
        "{ranked}"
    );
    // Without a recording, one line says replays add the page, and the
    // scroll depth stands in; with one, the link replaces the line.
    assert!(html.contains("class=\"muted small no-replay\""));
    assert!(html.contains("aria-label=\"Scroll depth\""));
    let rec = heatmap(
        &demo(),
        &map,
        Some("/p/d/heatmap/overlay?x"),
        &view("clicks"),
    )
    .into_string();
    assert!(!rec.contains("no-replay") && rec.contains("/p/d/heatmap/overlay?x"));
    // The modes the data has are tabs, one current; rage keeps rage only.
    let nav = part(&html, "aria-label=\"Mode\"", "</nav>");
    assert_eq!(nav.matches("<a ").count(), 3);
    assert_eq!(nav.matches("aria-current=\"page\"").count(), 1);
    let rage = heatmap(&demo(), &map, None, &view("rage")).into_string();
    clean(&rage);
    let ranked = part(&rage, "class=\"ranked-bars\"", "</ol>");
    assert!(ranked.contains(">Buy<") && !ranked.contains(">Save<"));
    assert!(rage.matches("<circle").count() < html.matches("<circle").count());
    clean(&heatmap(&demo(), &map, None, &view("scroll")).into_string());
    // A page without scroll data has no Scroll depth tab, and asking for it
    // shows the clicks.
    let mut bare = list.clone();
    bare[0].median_scroll = -1.0;
    let html = heatmap(
        &demo(),
        &map,
        None,
        &HeatmapView {
            mode: "scroll",
            pages: &bare,
            bar: &bar,
            filters: &filters,
        },
    )
    .into_string();
    let nav = part(&html, "aria-label=\"Mode\"", "</nav>");
    assert!(!nav.contains("mode=scroll"));
    assert!(part(nav, "<a ", "</a>").contains("aria-current=\"page\""));
}

#[test]
fn the_heatmap_is_a_behaviour_tab_current_on_its_page_and_has_an_empty_state() {
    let empty = ClickMap {
        path: String::new(),
        cells: vec![],
        clicks: 0,
        viewport: 0,
    };
    let html = heatmap(
        &demo(),
        &empty,
        None,
        &HeatmapView {
            mode: "clicks",
            pages: &[],
            bar: &Board::default(),
            filters: &Filters::default(),
        },
    )
    .into_string();
    clean(&html);
    let tabs = part(&html, "aria-label=\"Behaviour\"", "</nav>");
    assert!(tabs.contains("href=\"/p/d/heatmap\" aria-current=\"page\""));
    assert!(tabs.contains("href=\"/p/d/pages\"") && !tabs.contains("/pages\" aria-current"));
    assert!(html.contains("heat-empty") && !html.contains("Most clicked"));
}

#[test]
fn forms_draw_a_longer_funnel_bar_for_a_field_more_sessions_reach() {
    use openlens_engine::forms::{FieldStats, FormStats};
    let field = |name: &str, sessions| FieldStats {
        name: name.into(),
        sessions,
        ..FieldStats::default()
    };
    let list = [FormStats {
        form: "signup".into(),
        path: "/join".into(),
        starts: 10,
        submits: 4,
        fields: vec![field("email", 9), field("phone", 3)],
        partial: true,
        ..FormStats::default()
    }];
    let html = forms(&demo(), &Board::default(), &Filters::default(), &list).into_string();
    clean(&html);
    assert!(html.contains("Counted on part of the sessions"));
    assert_eq!(html.matches("class=\"card table-card\"").count(), 1);
    let w = bar_widths(&html);
    assert_eq!(w.len(), 2);
    assert!(w[0] > w[1], "{w:?}");
}

#[test]
fn feature_flow_colours_nodes_by_class_and_keeps_the_table_as_a_disclosure() {
    use openlens_engine::flows::{EXIT, FlowLink, SUCCESS};
    let link = |step, from: &str, to: &str, sessions| FlowLink {
        step,
        from: from.into(),
        to: to.into(),
        sessions,
    };
    let flow = openlens_engine::Flow {
        steps: vec![
            vec![("search".into(), 10)],
            vec![(SUCCESS.into(), 6), (EXIT.into(), 4)],
        ],
        links: vec![link(0, "search", SUCCESS, 6), link(0, "search", EXIT, 4)],
        sessions: 10,
        succeeded: 6,
        partial: true,
        ..openlens_engine::Flow::default()
    };
    let html = flows(
        &demo(),
        &Board::default(),
        &Filters::default(),
        &flow,
        &[],
        &openlens_engine::FlowQuery::default(),
        None,
    )
    .into_string();
    clean(&html);
    assert!(html.contains("Measured on part of the sessions"));
    assert!(html.contains("class=\"node s0\"") && html.contains("class=\"node ok\""));
    let table = part(
        &html,
        "<details class=\"card disclose flow-table\"",
        "</details>",
    );
    assert!(table.contains("As a table"));
}

/// Changing a filter keeps the view on screen: the forms and the words that
/// remove a filter carry the feature it starts at, or the paths to success.
#[test]
fn feature_flow_keeps_its_view_when_a_filter_changes() {
    let page = |asked: openlens_engine::FlowQuery| {
        flows(
            &demo(),
            &Board::default(),
            &Filters {
                internal: true,
                ..Filters::default()
            },
            &openlens_engine::Flow::default(),
            &[],
            &asked,
            None,
        )
        .into_string()
    };
    let after = page(openlens_engine::FlowQuery {
        from: Some("export".into()),
        to_success: false,
    });
    let hidden = r#"type="hidden" name="from" value="export""#;
    for form in bar_forms(&after) {
        assert!(form.contains(hidden), "{form}");
    }
    assert!(after.contains("from=export&amp;env="), "{after}");
    let paths = page(openlens_engine::FlowQuery {
        from: None,
        to_success: true,
    });
    let hidden = r#"type="hidden" name="to" value="success""#;
    for form in bar_forms(&paths) {
        assert!(form.contains(hidden), "{form}");
    }
    assert!(paths.contains("to=success&amp;env="), "{paths}");
    for start in bar_forms(&page(openlens_engine::FlowQuery::default())) {
        assert!(
            !start.contains(r#"name="from""#) && !start.contains(r#"name="to""#),
            "{start}"
        );
    }
}

#[test]
fn feature_flow_shows_the_paths_to_success_that_left_the_board() {
    // #620: the board's "Paths to value" is on Feature flow's "Paths to
    // success" tab, with the features' names.
    let flow = openlens_engine::Flow::default();
    let j = openlens_engine::Journey {
        success: "export_done".into(),
        feature: "export".into(),
        path: vec!["home".into(), "search".into()],
        users: 5,
        share: 0.5,
    };
    let taken = [j];
    let names = [("search".to_owned(), "Search".to_owned())];
    let render = |to_success, paths| {
        let asked = openlens_engine::FlowQuery {
            to_success,
            ..Default::default()
        };
        flows(
            &demo(),
            &Board::default(),
            &Filters::default(),
            &flow,
            &names,
            &asked,
            paths,
        )
        .into_string()
    };
    let html = render(true, Some(&taken[..]));
    clean(&html);
    let card = part(&html, r#"id="pts-h""#, "</section>");
    assert!(card.contains("Paths to success"), "{card}");
    let path = part(card, "<ul class=\"journeys\">", "</ul>");
    assert!(
        path.find(">home<") < path.find(">Search<")
            && path.find(">Search<") < path.find("export_done"),
        "{path}"
    );
    assert!(path.contains("5 users"), "{path}");
    // Not on the tab that starts from the start.
    assert!(!render(false, None).contains(r#"id="pts-h""#));
    // Without a path, the card says why; paths that could not be read are
    // not "none" (#1198).
    let card = |paths| {
        let html = render(true, paths);
        part(&html, r#"id="pts-h""#, "</section>").to_owned()
    };
    let none = card(Some(&taken[..0]));
    assert!(none.contains("No path yet"), "{none}");
    let unread = card(None);
    assert!(unread.contains("not available right now"), "{unread}");
    assert!(!unread.contains("No path yet"), "{unread}");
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

#[test]
fn the_pages_page_holds_the_web_vitals_that_left_the_board() {
    // #620: the board's Web Vitals card, its "why and what to do" under
    // a vital that is not good, is on Pages (the Speed tile's page).
    let vitals = [vital("LCP", 4800.0, "poor"), vital("INP", 120.0, "good")];
    let html = pages(
        &demo(),
        &Board::default(),
        &[],
        Some(&vitals),
        None,
        None,
        &Filters::default(),
    )
    .into_string();
    clean(&html);
    let card = part(&html, r#"id="wv-h""#, "</section>");
    assert!(card.contains("LCP") && card.contains("INP"), "{card}");
    assert_eq!(card.matches("Why and what to do").count(), 1, "{card}");
    assert!(card.contains("Make the hero image smaller"), "{card}");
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
    let html = pages(
        &demo(),
        &Board::default(),
        &[],
        Some(&[once]),
        None,
        None,
        &Filters::default(),
    )
    .into_string();
    let card = part(&html, r#"id="wv-h""#, "</section>");
    assert!(
        card.contains("1 sample<") && card.contains("Why and what to do"),
        "{card}"
    );
    assert!(card.contains("72%") && card.contains("load time"), "{card}");
    // Nothing measured: the card says so.
    let html = pages(
        &demo(),
        &Board::default(),
        &[],
        Some(&[]),
        None,
        None,
        &Filters::default(),
    )
    .into_string();
    assert!(part(&html, r#"id="wv-h""#, "</section>").contains("No measurements yet"));
}

/// A column empty on every row is left out, and the line under the table
/// says what has not arrived; one row with data brings the column back.
#[test]
fn pages_leave_out_the_columns_no_row_fills() {
    let mut bare = page("/pricing", 10, vec![]);
    bare.median_scroll = -1.0;
    let html = pages(
        &demo(),
        &Board::default(),
        &[bare.clone()],
        Some(&[]),
        None,
        None,
        &Filters::default(),
    )
    .into_string();
    clean(&html);
    for gone in [
        "Reach half",
        "Reach the end",
        "Most clicked",
        "Rage clicks",
        "Web Vitals",
    ] {
        let head = part(&html, "<thead>", "</thead>");
        assert!(!head.contains(gone), "{gone}: {head}");
    }
    assert!(
        html.contains("No scroll depth or clicks received yet"),
        "{html}"
    );
    let row = part(&html, "<tbody>", "</tbody>");
    assert_eq!(row.matches("<td").count(), 4, "{row}");
    let full = [bare, page("/docs", 5, vec![hot("Buy", 3, 1)])];
    let html = pages(
        &demo(),
        &Board::default(),
        &full,
        Some(&[]),
        None,
        None,
        &Filters::default(),
    )
    .into_string();
    for back in ["Reach half", "Most clicked", "Rage clicks"] {
        assert!(html.contains(back), "{back}");
    }
    assert!(!html.contains("received yet"), "{html}");
    let body = part(&html, "<tbody>", "</tbody>");
    assert_eq!(body.matches("<td").count(), 2 * 8, "{body}");
}

/// The heatmap is that of the page it is opened from: every link of it keeps
/// the filters, and it says which environment it shows.
#[test]
fn a_heatmap_keeps_the_filters_and_names_its_environment() {
    let f = Filters {
        environment: "staging".into(),
        role: Some("admin".into()),
        ..Filters::default()
    };
    let list = [page("/pricing", 10, vec![hot("Buy", 9, 2)])];
    let map = ClickMap {
        path: "/pricing".into(),
        cells: vec![(10, 4, 9, 2)],
        clicks: 9,
        viewport: 1280,
    };
    let view = HeatmapView {
        mode: "rage",
        pages: &list,
        bar: &Board::default(),
        filters: &f,
    };
    let kept = "?path=%2Fpricing&amp;env=staging&amp;role=admin";
    let html = heatmap(&demo(), &map, None, &view).into_string();
    let main = &html[html.find("<main").unwrap()..];
    assert!(main.contains("<strong>staging</strong>"), "{main}");
    assert!(main.contains(&format!("/p/d/heatmap{kept}&amp;mode=scroll")));
    // The page picker and the filter bar keep the rest.
    let picker = part(main, "aria-label=\"Pick a page\"", "</form>");
    assert!(picker.contains(r#"name="env" value="staging""#), "{picker}");
    for bar in bar_forms(&html) {
        for own in [
            r#"name="path" value="/pricing""#,
            r#"name="mode" value="rage""#,
        ] {
            assert!(bar.contains(own), "{own}: {bar}");
        }
    }
    // The word that removes the role keeps the page, the view and the rest.
    let word = part(&html, "class=\"chip word\"", "</a>");
    let rest = "/p/d/heatmap?path=%2Fpricing&amp;mode=rage&amp;env=staging\"";
    assert!(word.contains(rest), "{word}");
    let over = heatmap_overlay(&demo(), "/pricing", "s1", &f).into_string();
    assert!(over.contains(&format!("/p/d/heatmap.json{kept}")), "{over}");
    assert!(over.contains("<strong>staging</strong>"), "{over}");
    // The Pages page leads there with its own filters.
    let from = pages(&demo(), &Board::default(), &list, Some(&[]), None, None, &f);
    assert!(from.into_string().contains(&format!("/p/d/heatmap{kept}")));
}
