//! The Behaviour screens (#548): Breakdown, Pages, Heatmap, Forms and
//! Feature flow.

#![allow(clippy::unwrap_used)]

use super::*;
use openlens_engine::commands::pages::{Dead, DeadElement};
use openlens_engine::{At, BreakdownRow, ClickMap, Element, Hotspot, PageStats, Reached};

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

/// The heatmap of `path`, with these filters and what was read of it.
fn heat(
    (path, mode): (&str, &'static str),
    read: Option<Result<HeatmapRead<'_>, &str>>,
    overlay: Option<&str>,
    filters: &Filters,
) -> String {
    let html = heatmap(
        &demo(),
        &HeatmapView {
            path,
            mode,
            read,
            overlay,
            pages: &[page("/pricing", 10, vec![]), page("/docs", 4, vec![])],
            bar: &Board::default(),
            filters,
        },
    )
    .into_string();
    clean(&html);
    html
}

fn clicked(label: &str, people: i64, rage: i64, y: i64) -> Element {
    Element {
        spot: hot(label, people * 2, rage),
        people,
        tag: None,
        at: Some(At { x: 0.5, y }),
    }
}

fn clicks_of_pricing() -> ClickMap {
    ClickMap {
        path: "/pricing".into(),
        cells: vec![(25, 4, 18, 2), (20, 8, 6, 0)],
        clicks: 24,
        viewport: 1280,
    }
}

/// The clicks: a sketch that names its first elements, and the list of all
/// of them by people, with the rage clicks in words (#1439).
#[test]
fn the_heatmap_says_in_a_list_what_its_sketch_draws() {
    let map = clicks_of_pricing();
    let elements = [
        clicked("Buy", 9, 2, 100),
        // Under the box of Buy: left to the list.
        clicked("Save <now>", 12, 0, 104),
        clicked("Help", 5, 1, 700),
    ];
    let far = Reached {
        people: 30,
        visits: 40,
        tenths: vec![],
    };
    let read = HeatmapRead {
        map: &map,
        elements: &elements,
        scroll: Some(&far),
        dead: None,
        days: ("2020-12-01", "2020-12-28"),
    };
    let f = Filters::default();
    let html = heat(("/pricing", "clicks"), Some(Ok(read)), None, &f);
    let list = part(&html, "class=\"heat-list\"", "</ol>");
    let at = |l: &str| list.find(l).unwrap();
    assert!(at("Save &lt;now&gt;") < at("Buy") && at("Buy") < at("Help"));
    assert!(list.contains("2 rage clicks") && list.contains("1 rage click<"));
    assert!(html.contains("12 of the 30 people on this page clicked"));
    assert!(html.contains("1 to 28 December 2020"));
    let sketch = part(&html, "<svg class=\"heatmap\"", "</svg>");
    assert!(sketch.contains("most on Buy, Save &lt;now&gt;, Help"));
    assert!(sketch.contains(">Buy</text>") && !sketch.contains("now&gt;</text>"));
    assert_eq!(sketch.matches("class=\"box\"").count(), 2);
    assert_eq!(sketch.matches("<circle").count(), 2);
    // The button needs a recorded visit; one line says so without any.
    assert!(html.contains("no-replay") && !html.contains("See it on the real page"));
    let over = Some("/p/d/heatmap/overlay?x");
    let rec = heat(("/pricing", "clicks"), Some(Ok(read)), over, &f);
    assert!(!rec.contains("no-replay") && rec.contains("/p/d/heatmap/overlay?x"));
    // Three views, one current.
    let views = part(&html, "aria-label=\"What to show\"", "</nav>");
    assert_eq!(views.matches("<a ").count(), 3);
    assert_eq!(views.matches("aria-current").count(), 1);
    assert_eq!(heatmap_mode(Some("rage")), "rage");
    assert_eq!(heatmap_mode(Some("nothing")), "clicks");
}

/// The clicks without effect are dark, not the red of an error; the view
/// says what it reads, and how to get it when there is nothing (#1439).
#[test]
fn clicks_without_effect_say_their_recordings_and_are_not_errors() {
    let map = clicks_of_pricing();
    let elements = [clicked("Buy", 9, 0, 100)];
    let one = |label: Option<&str>, people, at, examples: &[&str]| DeadElement {
        label: label.map(str::to_owned),
        people,
        sessions: people,
        examples: examples.iter().map(|s| (*s).to_owned()).collect(),
        at,
    };
    let at = Some(At { x: 0.5, y: 100 });
    let mut dead = Dead {
        days: 14,
        recordings: 120,
        capped: true,
        elements: Some(vec![
            one(Some("Buy"), 7, at, &["s/1", "s2"]),
            one(None, 1, None, &["s2", "s3", "s4"]),
        ]),
        note: String::new(),
    };
    let f = Filters::default();
    let show = |dead: Option<&Dead>| {
        let read = HeatmapRead {
            map: &map,
            elements: &elements,
            scroll: None,
            dead,
            days: ("2020-12-01", "2020-12-28"),
        };
        heat(("/pricing", "rage"), Some(Ok(read)), None, &f)
    };
    let html = show(Some(&dead));
    let main = part(&html, "<main", "</main>");
    assert!(main.contains("7 people clicked"), "{main}");
    assert!(main.contains("120 recorded sessions of the last 14 days, the most recent ones"));
    assert!(main.contains("An element without a name") && main.contains("Not on the sketch"));
    assert_eq!(main.matches("class=\"dot dead\"").count(), 1);
    for red in ["tone-worse", "tone-bad", "dot rage"] {
        assert!(!main.contains(red), "{red}: {main}");
    }
    assert!(main.contains("Watch 3 sessions") && !main.contains("/replays/s4"));
    assert!(main.contains("href=\"/p/d/replays/s%2F1\""), "{main}");

    dead.elements = Some(vec![]);
    let none = show(Some(&dead));
    assert!(none.contains("had an effect") && none.contains("120 recorded sessions"));
    assert!(!part(&none, "<main", "</main>").contains("Watch "));
    dead.elements = None;
    dead.recordings = 0;
    dead.note = "No session was recorded in the last 14 days.".into();
    let html = show(Some(&dead));
    let main = part(&html, "<main", "</main>");
    assert!(main.contains(&dead.note) && main.contains("href=\"/p/d/replays\""));
    assert!(!main.contains("0 people"));
}

/// How far: ten bands and the same ten numbers in the list.
#[test]
fn how_far_people_go_is_ten_bands_and_a_list() {
    let map = clicks_of_pricing();
    let far = Reached {
        people: 30,
        visits: 40,
        tenths: (0..10).map(|i| 1.0 - f64::from(i) * 0.05).collect(),
    };
    let f = Filters::default();
    let show = |scroll: Option<&Reached>| {
        let read = HeatmapRead {
            map: &map,
            elements: &[],
            scroll,
            dead: None,
            days: ("2020-12-01", "2020-12-28"),
        };
        heat(("/pricing", "scroll"), Some(Ok(read)), None, &f)
    };
    let html = show(Some(&far));
    assert_eq!(html.matches("class=\"band\"").count(), 10);
    let list = part(&html, "class=\"heat-list\"", "</ol>");
    assert_eq!(list.matches("<li>").count(), 10);
    assert!(list.contains("The end") && list.contains(">55%<"), "{list}");
    assert!(html.contains("55% of visits reach the end of the page."));
    assert!(show(None).contains("could not be read"));
    let none = Reached {
        people: 3,
        visits: 0,
        tenths: vec![],
    };
    assert!(show(Some(&none)).contains("No visit with a measured scroll"));
}

#[test]
fn the_heatmap_is_a_behaviour_tab_current_on_its_page_and_has_an_empty_state() {
    let html = heat(("", "clicks"), None, None, &Filters::default());
    let tabs = part(&html, "aria-label=\"Behaviour\"", "</nav>");
    assert!(tabs.contains("href=\"/p/d/heatmap\" aria-current=\"page\""));
    assert!(tabs.contains("href=\"/p/d/pages\"") && !tabs.contains("/pages\" aria-current"));
    assert!(html.contains("heat-empty") && !html.contains("What people click"));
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

/// The sessions of these paths, none with a success.
fn flow_of(paths: &[(&[&str], usize)]) -> openlens_engine::Flow {
    let sessions: Vec<openlens_engine::flows::Session> = paths
        .iter()
        .flat_map(|(path, n)| {
            let path: Vec<String> = path.iter().map(|k| (*k).to_owned()).collect();
            std::iter::repeat_n((path, None), *n)
        })
        .collect();
    openlens_engine::flows::fold(&sessions, &openlens_engine::FlowQuery::default())
}

/// Feature flow for these filters, with no first success read.
fn flow_page(
    f: &Filters,
    flow: &openlens_engine::Flow,
    asked: &openlens_engine::FlowQuery,
    first: Option<&openlens_engine::first_success::FirstSuccess>,
) -> String {
    let names = [("search".to_owned(), "Search".to_owned())];
    let view = FlowView {
        flow,
        days: ("2026-01-01", "2026-01-28"),
        first,
        first_note: None,
        features: &names,
        asked,
    };
    flows(&demo(), &Board::default(), f, &view).into_string()
}

#[test]
fn feature_flow_draws_three_steps_and_says_the_first_in_words() {
    let mut flow = flow_of(&[
        (&["search", "cart", "pay", "done"], 3),
        (&["search", "cart"], 2),
        (&["search"], 4),
        (&["home"], 1),
    ]);
    flow.partial = true;
    let starts = [
        (vec!["search", "cart"], 5),
        (vec!["search", "cart", "pay"], 3),
    ];
    flow.paths = starts
        .iter()
        .map(|(keys, n)| openlens_engine::flows::Start {
            features: keys.iter().map(|k| (*k).to_owned()).collect(),
            sessions: *n,
            people: *n,
        })
        .collect();
    let asked = openlens_engine::FlowQuery::default();
    let html = flow_page(&Filters::default(), &flow, &asked, None);
    clean(&html);
    let said = part(&html, "<p class=\"flow-said\">", "</p>");
    assert!(
        said.contains("<strong>Search</strong> starts 9 of the 10 sessions. 5 go on to cart."),
        "{said}"
    );
    let drawing = part(&html, "<svg class=\"flow\"", "</svg>");
    for has in [
        ">First<",
        ">Then<",
        ">And then<",
        "Search: 9 sessions, 5 go on, 4 stop here",
    ] {
        assert!(drawing.contains(has), "{has}: {drawing}");
    }
    // Neither the fourth step nor a box for the ends of the sessions.
    assert!(
        !drawing.contains(">done<") && !drawing.contains("exit"),
        "{drawing}"
    );
    assert_eq!(drawing.matches("move most").count(), 1, "{drawing}");
    // The list says the same; the stylesheet takes one of the two away.
    let list = part(&html, "<div class=\"flow-list\">", "</ol>");
    assert!(list.contains("cart") && list.contains(">5<"), "{list}");
    assert!(crate::CSS.contains(".flow-list { display: none; }"));
    assert!(crate::CSS.contains(".flow-draw, .flow-key { display: none; }"));
    assert!(html.contains("Measured on part of the sessions"));
    // Every step and the ends are in the table, closed.
    let table = part(
        &html,
        "<details class=\"card disclose flow-table\">",
        "</details>",
    );
    assert!(
        table.contains("As a table") && table.contains("done"),
        "{table}"
    );
    assert!(table.contains("stops here"), "{table}");
}

#[test]
fn a_flow_without_a_session_says_where_features_come_from() {
    let asked = openlens_engine::FlowQuery::default();
    let flow = openlens_engine::Flow::default();
    let html = flow_page(&Filters::default(), &flow, &asked, None);
    clean(&html);
    assert!(html.contains("No session used a feature in this period."));
    assert!(!html.contains("flow-table") && !html.contains("<svg class=\"flow\""));
}

/// Changing a filter keeps the view on screen: the forms and the words that
/// remove a filter carry the feature it starts at, or the paths to success.
#[test]
fn feature_flow_keeps_its_view_when_a_filter_changes() {
    let page = |asked: openlens_engine::FlowQuery| {
        let f = Filters {
            internal: true,
            ..Filters::default()
        };
        flow_page(&f, &openlens_engine::Flow::default(), &asked, None)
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
    // The two dates of the period have the same names, in fields of their own.
    for start in bar_forms(&page(openlens_engine::FlowQuery::default())) {
        assert!(
            !start.contains(r#"type="hidden" name="from""#)
                && !start.contains(r#"type="hidden" name="to""#),
            "{start}"
        );
    }
}

#[test]
fn feature_flow_shows_the_way_to_a_first_success_in_every_view() {
    use openlens_engine::first_success::{Before, FirstSuccess, Way};
    let first = FirstSuccess {
        days: 90,
        reached: 9,
        features: vec![Before {
            feature: "search".into(),
            people: 7,
            share: 0.78,
        }],
        paths: vec![Way {
            features: vec!["home".into(), "search".into()],
            people: 5,
            share: 0.56,
        }],
        left_out: false,
    };
    let flow = openlens_engine::Flow::default();
    let card = |to_success, first: Option<&FirstSuccess>| {
        let asked = openlens_engine::FlowQuery {
            to_success,
            ..Default::default()
        };
        let html = flow_page(&Filters::default(), &flow, &asked, first);
        clean(&html);
        part(&html, r#"id="pts-h""#, "</section>").to_owned()
    };
    for to_success in [false, true] {
        let card = card(to_success, Some(&first));
        assert!(card.contains("The way to a first success"), "{card}");
        assert!(card.contains(">90 days<"), "{card}");
        assert!(
            card.contains("<strong>7 of 9</strong> go through Search."),
            "{card}"
        );
        let path = part(&card, "<ol class=\"paths-list\">", "</ol>");
        assert!(path.find(">home<") < path.find(">Search<"), "{path}");
        assert!(path.contains(">5<"), "{path}");
    }
    // Without a path, the card says why; a way that could not be read is
    // not "none" (#1198).
    let empty = FirstSuccess {
        days: 90,
        ..FirstSuccess::default()
    };
    let none = card(true, Some(&empty));
    assert!(none.contains("No path yet"), "{none}");
    let unread = card(true, None);
    assert!(unread.contains("could not be read"), "{unread}");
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
    let map = clicks_of_pricing();
    let read = HeatmapRead {
        map: &map,
        elements: &[],
        scroll: None,
        dead: None,
        days: ("2020-12-01", "2020-12-28"),
    };
    let kept = "?path=%2Fpricing&amp;env=staging&amp;role=admin";
    // A period it cannot read is said in place, and the filters stay.
    let why = "choose a shorter period";
    let refused = heat(("/pricing", "rage"), Some(Err(why)), None, &f);
    assert!(refused.contains(why) && refused.contains("value=\"/pricing\""));
    let html = heat(("/pricing", "rage"), Some(Ok(read)), None, &f);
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
