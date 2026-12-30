//! The events page (#544): a refine form, the active filters and the
//! event table with day groups and a pager.

use super::*;
use crate::tables::{EventCols, event_table, pager};
use openlens_engine::tracking::Declared;

/// The events page's own filters as query pairs, minus `drop` (env, role,
/// release and team come first, as on every page). Never the cursor.
fn events_url(pid: &str, f: &Filters, eq: &openlens_engine::EventQuery, drop: &str) -> String {
    let mut url = detail_url(pid, "/events", f);
    let days = eq.days.map(|d| d.to_string());
    let own = [
        ("family", eq.family.as_deref()),
        ("event", eq.event.as_deref()),
        ("person", eq.person.as_deref()),
        ("path", eq.path.as_deref()),
        ("browser", eq.browser.as_deref()),
        ("search", eq.search.as_deref()),
        ("days", days.as_deref()),
        ("sort", eq.sort.as_deref()),
    ];
    for (k, v) in own {
        if let Some(v) = v.filter(|_| k != drop) {
            url.push('&');
            url.push_str(k);
            url.push('=');
            url.push_str(&url_enc(v));
        }
    }
    url
}

/// Recent events, after the events the map declares (#1079), when it
/// declares some.
pub fn events(
    p: &ProjectInfo<'_>,
    b: &Board,
    rows: &[EventRow],
    declared: &[Declared],
    f: &Filters,
    eq: &openlens_engine::EventQuery,
    next: Option<&str>,
) -> Markup {
    let sort = eq.sort.as_deref().unwrap_or("time");
    let days = eq.days.unwrap_or(30);
    let later_page = eq.before.is_some();
    let first = events_url(p.id, f, eq, "");
    let active: Vec<(&str, &str, String)> = [
        (
            "family",
            "Family",
            eq.family.as_deref().map(|k| family_label(k).to_owned()),
        ),
        ("event", "Event", eq.event.clone()),
        ("person", "User", eq.person.clone()),
        ("path", "Page", eq.path.clone()),
        ("browser", "Browser", eq.browser.clone()),
        ("search", "Search", eq.search.clone()),
    ]
    .into_iter()
    .filter_map(|(k, l, v)| Some((k, l, v?)))
    .collect();
    let mut links: Vec<(&str, &str)> = Vec::new();
    if later_page {
        links.push((first.as_str(), "First page"));
    }
    if let Some(n) = next {
        links.push((n, if sort == "time" { "Older" } else { "Next 100" }));
    }
    // The page size is in the intro: say only what this page holds.
    let shown = format!(
        "{} {} on this page",
        rows.len(),
        if rows.len() == 1 { "event" } else { "events" }
    );
    // The page's own filters ride along in every chip's form (#589), and
    // the context rides along in the refine form.
    let days_s = eq.days.map(|d| d.to_string());
    let own: Vec<(&str, &str)> = [
        ("family", eq.family.as_deref()),
        ("event", eq.event.as_deref()),
        ("person", eq.person.as_deref()),
        ("path", eq.path.as_deref()),
        ("browser", eq.browser.as_deref()),
        ("search", eq.search.as_deref()),
        ("days", days_s.as_deref()),
        ("sort", eq.sort.as_deref()),
    ]
    .into_iter()
    .filter_map(|(k, v)| Some((k, v?)))
    .collect();
    let mut context = kept_filters(f, Ctx::Team, &[]);
    if f.internal {
        context.push(("internal".into(), "1".into()));
    }
    layout_in(
        "Events",
        Some(p),
        context_bar_kept(p.id, b, f, "/events", &own, false),
        html! {
            div.heading {
                div {
                    h1 { "Events" }
                    p.muted {
                        @match sort { "event" => "By event name", "person" => "By user", _ => "Newest first" }
                        ", last " (days) (if days == 1 { " day" } else { " days" }) ", 100 per page. Times in " (f.tz) "."
                    }
                }
                div.actions {
                    a.btn href=(detail_url(p.id, "/breakdown?by=role", f)) { "Break down" }
                    a.btn href={ "/p/" (p.id) "/settings/data" } { (icon("download")) "Export" }
                }
            }
            form.card.refine method="get" action={ "/p/" (p.id) "/events" } aria-label="Refine the events" data-autosubmit {
                @for (k, v) in &context { input type="hidden" name=(k) value=(v); }
                label.sm { "Family "
                    select name="family" {
                        option value="" { "All families" }
                        @for (k, label, _) in openlens_engine::FAMILIES {
                            option value=(k) selected[eq.family.as_deref() == Some(*k)] { (label) }
                        }
                    }
                }
                label { "Event " input type="text" name="event" value=[eq.event.as_deref()] placeholder="any" maxlength="200"; }
                label { "User " input type="text" name="person" value=[eq.person.as_deref()] placeholder="any" maxlength="200"; }
                label { "Page " input type="text" name="path" value=[eq.path.as_deref()] placeholder="/settings" maxlength="200"; }
                // Asked from a link: Apply keeps them.
                @for (k, v) in [("browser", &eq.browser), ("search", &eq.search)] {
                    @if let Some(v) = v { input type="hidden" name=(k) value=(v); }
                }
                label.sm { "Period "
                    select name="days" {
                        // A link can ask for another period: Apply keeps it.
                        @if ![1, 7, 30, 90].contains(&days) { option value=(days) selected { (days) " days" } }
                        @for (d, l) in [(1, "24 hours"), (7, "7 days"), (30, "30 days"), (90, "90 days")] {
                            option value=(d) selected[days == d] { (l) }
                        }
                    }
                }
                label.sm { "Sort "
                    select name="sort" {
                        option value="time" selected[sort == "time"] { "Newest first" }
                        option value="event" selected[sort == "event"] { "Event name" }
                        option value="person" selected[sort == "person"] { "User" }
                    }
                }
                button.btn.primary type="submit" { "Apply" }
            }
            div.active-filters {
                span { "Showing" }
                strong { (shown) }
                @if active.is_empty() { span { "· no extra filter" } }
                @else {
                    @for (k, l, v) in &active {
                        a href=(events_url(p.id, f, eq, k)) title="Remove this filter" {
                            (l) ": " span.mono { (v) } span aria-hidden="true" { " ×" } span.sr-only { " (remove)" }
                        }
                    }
                }
            }
            @if !declared.is_empty() { (declared_card(p.id, declared, &f.tz)) }
            @if rows.is_empty() {
                @let clear = events_url(p.id, f, &openlens_engine::EventQuery::default(), "");
                @let cta = (!active.is_empty() || later_page).then_some(("Clear the filters", clear.as_str()));
                (empty_state("events", "Nothing matches: widen the period or clear a filter.", cta))
            } @else {
                (event_table(
                    p.id,
                    "Events",
                    html! {},
                    rows,
                    &f.tz,
                    EventCols { user: true, role: true, groups: sort == "time" },
                    pager(&shown, &links),
                ))
            }
        },
    )
}

/// The events the map declares (#1079, D-175), each with its feature,
/// its properties, how many arrived in 30 days and when the last did.
fn declared_card(pid: &str, declared: &[Declared], tz: &str) -> Markup {
    html! {
        section.card.wide aria-labelledby="declared-h" {
            h2 #declared-h { (icon("task")) "Declared events" " " span.count { (declared.len()) } }
            table.plain {
                thead { tr { th { "Event" } th { "Feature" } th { "Properties" } (th_num("Events (30 d)")) th { "Last seen" } } }
                tbody {
                    @for d in declared {
                        tr {
                            td { a href={ "/p/" (pid) "/events?event=" (url_enc(&d.name)) } { code { (d.name) } } }
                            td { a href={ "/p/" (pid) "/features/" (url_enc(&d.feature)) } { (d.feature) } }
                            td {
                                @for (i, prop) in d.props.iter().enumerate() {
                                    @if i > 0 { ", " }
                                    code { (prop) }
                                    @if d.required.contains(prop) { span.muted { " (required)" } }
                                }
                            }
                            td.num { (compact(d.events)) }
                            td {
                                @match &d.last_seen {
                                    Some(t) => { (local_time(t, tz, false)) }
                                    None => { span.muted { "None in 30 days" } }
                                }
                            }
                        }
                    }
                }
            }
            p.muted.small { "Declared under " code { "events:" } " in the feature map. Map health says when one stops arriving, arrives without a required property, or when the app sends an event no feature declares." }
        }
    }
}

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used)]
    use super::*;

    fn row(ts: &str) -> EventRow {
        EventRow {
            timestamp: ts.into(),
            uuid: "e1".into(),
            event: "$error".into(),
            distinct_id: "u1".into(),
            role: None,
            path: Some("/billing".into()),
            feature: None,
            release: None,
            session_id: None,
            browser: None,
        }
    }

    /// A period that is not in the list stays when *Apply* is pressed.
    #[test]
    fn the_period_of_a_link_is_an_option_of_the_form() {
        let p = ProjectInfo {
            id: "d",
            name: "D",
            key: "k",
        };
        let chosen = |days: Option<i64>| {
            let eq = openlens_engine::EventQuery {
                days,
                limit: 100,
                ..Default::default()
            };
            let f = Filters::default();
            let html = render(events(&p, &Board::default(), &[], &[], &f, &eq, None));
            let select = &html[html.find("<select name=\"days\"").unwrap()..];
            let select = &select[..select.find("</select>").unwrap()];
            assert_eq!(select.matches(" selected").count(), 1, "{select}");
            let option = select.split("<option").find(|o| o.contains(" selected"));
            option.unwrap().to_owned()
        };
        for days in [1, 14, 30, 60] {
            assert!(chosen(Some(days)).contains(&format!("value=\"{days}\"")));
        }
        assert!(chosen(None).contains("value=\"30\""));
    }

    /// A later page links back to the first one with every filter kept
    /// and the cursor dropped.
    #[test]
    fn the_pager_keeps_the_current_filters() {
        let p = ProjectInfo {
            id: "d",
            name: "D",
            key: "k",
        };
        let f = Filters {
            environment: "staging".into(),
            role: Some("admin".into()),
            tz: "UTC".into(),
            ..Filters::default()
        };
        let eq = openlens_engine::EventQuery {
            family: Some("error".into()),
            person: Some("u 1".into()),
            path: Some("/billing".into()),
            days: Some(7),
            before: Some("2026-11-26 09:00:00".into()),
            limit: 100,
            ..Default::default()
        };
        let html = render(events(
            &p,
            &Board::default(),
            &[row("2026-11-26 08:00:00"), row("2026-11-25 08:00:00")],
            &[],
            &f,
            &eq,
            Some("/p/d/events?next"),
        ));
        let pager = &html[html.find("class=\"pager\"").unwrap()..];
        let first = pager
            .split("href=\"")
            .nth(1)
            .unwrap()
            .split('"')
            .next()
            .unwrap();
        for kept in [
            "env=staging",
            "role=admin",
            "family=error",
            "person=u%201",
            "path=%2Fbilling",
            "days=7",
        ] {
            assert!(first.contains(kept), "{kept} in {first}");
        }
        assert!(!first.contains("before="));
        assert!(pager.contains("/p/d/events?next"));
        // Each active filter can be removed on its own, the others kept.
        let chips = &html[html.find("class=\"active-filters\"").unwrap()..];
        assert!(chips.contains("Errors") && chips.contains("u 1"));
        assert!(
            html.contains("class=\"card refine\"") && html.contains("class=\"card table-card\"")
        );
        assert!(
            !html.contains("style=")
                && !crate::palette_script::without_palette(&html).contains("<script")
        );
    }

    /// The `name=value` pairs of the hidden fields of the form whose
    /// popover or form id/label is `marker`.
    fn hidden_after(html: &str, marker: &str) -> Vec<(String, String)> {
        let start = html.find(marker).unwrap();
        let form = &html[start..start + html[start..].find("</form>").unwrap()];
        form.split("<input type=\"hidden\" name=\"")
            .skip(1)
            .map(|t| {
                let (k, rest) = t.split_once('"').unwrap();
                let v = rest.split("value=\"").nth(1).unwrap();
                (k.to_owned(), v[..v.find('"').unwrap()].to_owned())
            })
            .collect()
    }

    /// The context lives in the top bar's chips (#589): applying one keeps
    /// the page's own filters, and applying the refine form keeps the
    /// context.
    #[test]
    fn a_chip_keeps_the_page_filters_and_the_refine_form_keeps_the_chips() {
        let p = ProjectInfo {
            id: "d",
            name: "D",
            key: "k",
        };
        let f = Filters {
            environment: "staging".into(),
            role: Some("admin".into()),
            internal: true,
            tz: "UTC".into(),
            ..Filters::default()
        };
        let eq = openlens_engine::EventQuery {
            family: Some("error".into()),
            event: Some("a&b c".into()),
            person: Some("u 1".into()),
            path: Some("/billing".into()),
            days: Some(7),
            sort: Some("person".into()),
            limit: 100,
            ..Default::default()
        };
        let html = render(events(&p, &Board::default(), &[], &[], &f, &eq, None));
        let own = [
            ("family", "error"),
            ("event", "a&amp;b c"),
            ("person", "u 1"),
            ("path", "/billing"),
            ("days", "7"),
            ("sort", "person"),
        ];
        for chip in ["id=\"ctx-env\"", "id=\"ctx-filters\""] {
            let kept = hidden_after(&html, chip);
            for (k, v) in own {
                assert!(
                    kept.iter().any(|(a, b)| a == k && b == v),
                    "{chip} keeps {k}: {kept:?}"
                );
            }
        }
        // The word that removes the team keeps them too, encoded.
        let ctx = &html[html.find("class=\"context\"").unwrap()..];
        let team = ctx
            .split("class=\"chip word")
            .skip(1)
            .find(|c| c.contains("Team"))
            .unwrap();
        assert!(team.contains("person=u%201") && team.contains("event=a%26b%20c"));
        // The refine form holds only the page's own fields, plus the
        // context as hidden fields.
        let refine = hidden_after(&html, "aria-label=\"Refine the events\"");
        for (k, v) in [("env", "staging"), ("role", "admin"), ("internal", "1")] {
            assert!(refine.iter().any(|(a, b)| a == k && b == v), "{k}");
        }
        let start = html.find("aria-label=\"Refine the events\"").unwrap();
        let form = &html[start..start + html[start..].find("</form>").unwrap()];
        assert!(!form.contains("<select name=\"env\"") && !form.contains("<select name=\"role\""));
    }
}
