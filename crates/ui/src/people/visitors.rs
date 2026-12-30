//! People › Audience › All visitors (#1347): where they are, and on what
//! they come. Moved from the Audience page.

use super::{bar_rows, card, key_numbers, plain_tile};
use crate::*;

/// One of the lists of an audience: (value, visitors).
type Rows = fn(&openlens_engine::Audience) -> &[(String, i64)];

/// Everyone who comes (#225), logged in or not (#1168, D-193): the key
/// numbers and a world map of the visitors per country, then devices,
/// browsers, systems, languages and screens.
pub fn visitors(
    p: &ProjectInfo<'_>,
    b: &Board,
    f: &Filters,
    a: &openlens_engine::Audience,
    geo: bool,
) -> Markup {
    // With anonymous users, the counts are averages rounded to whole people:
    // the shares are made before that (D-322).
    let counted = a.counted();
    let max = counted.countries.iter().map(|c| c.1).max();
    let max = max.unwrap_or(1).max(1) as f64;
    let name = |iso: &str| -> String {
        world::COUNTRIES
            .iter()
            .find(|c| c.0 == iso)
            .map_or_else(|| iso.to_owned(), |c| c.1.to_owned())
    };
    let everyone = counted.all_visitors.max(1) as f64;
    // Each value of a list with its count and its share of the visitors.
    let shares = |of: Rows| -> Vec<(&String, i64, f64)> {
        let days = of(counted).iter().map(|(_, n)| *n as f64 / everyone);
        of(a)
            .iter()
            .zip(days)
            .map(|((v, n), s)| (v, *n, s))
            .collect()
    };
    let (countries, devices) = (shares(|a| &a.countries), shares(|a| &a.devices));
    // Five steps of one hue, on a square-root scale (a few big countries
    // would leave everyone else pale on a linear one).
    let step = |n: i64| -> u8 {
        if n <= 0 {
            0
        } else {
            1 + ((n as f64 / max).sqrt() * 4.0).min(4.0) as u8
        }
    };
    let (w, h) = world::SIZE;
    let list = |id: &str, title: &str, rows: Vec<(&String, i64, f64)>, by: Option<&str>| {
        let aside = html! {
            @if let Some(by) = by.filter(|_| !rows.is_empty()) {
                a href=(detail_url(p.id, &format!("/breakdown?by={by}"), f)) { "Break down by " (title.to_lowercase()) " →" }
            }
        };
        let body = html! {
            @if rows.is_empty() { p.muted.small { "Nothing yet." } }
            @else { (bar_rows(rows.into_iter().take(8))) }
        };
        card(id, title, aside, body)
    };
    // Imported events can have a country without the database.
    let known = geo || !a.countries.is_empty();
    let tiles = html! {
        (plain_tile("All visitors", html! { (compact(a.all_visitors)) }, format!("with a page view, last 30 days; {} of them users", compact(a.users))))
        (plain_tile("Countries", html! { (a.countries.len()) },
            (if known { "with at least one visitor" } else { "the country database is not installed" }).to_owned()))
        @match countries.first() {
            Some((iso, n, share)) => (plain_tile("Top country", html! { (name(iso)) small { (pct(*share)) } }, format!("{} visitors", compact(*n)))),
            None => (plain_tile("Top country", html! { "—" }, "no country known yet".to_owned())),
        }
        @match devices.first() {
            Some((d, n, share)) => (plain_tile("Top device", html! { (d) small { (pct(*share)) } },
                devices.get(1).map_or_else(|| format!("{} visitors", compact(*n)), |(d2, _, share)| format!("then {d2}, {}", pct(*share))))),
            None => (plain_tile("Top device", html! { "—" }, "no device known yet".to_owned())),
        }
    };
    layout_in(
        "All visitors",
        Some(p),
        context_bar(p.id, b, f, "/audience/visitors", false),
        html! {
            (page_head(&PageHead {
                title: "All visitors",
                about: Some(html! { "Everyone with a page view, logged in or not. The " em { "Active people" } " of Home counts users only, over its own period. IP addresses are used for the country and never stored." }),
                line: html! { strong { (compact(a.all_visitors)) } " visitors with a page view in the last 30 days, " (compact(a.users)) " of them are users" },
                actions: html! {},
            }))
            div.board.people {
                (key_numbers(tiles))
                section.card.pad.stack aria-labelledby="map-h" {
                    div.section-head { h2 id="map-h" { "Where they are" } }
                    @if !known { p.small.muted { "The country database is not installed on this server (it ships in the Docker image; see the deploy guide), so countries are unknown." } }
                    svg.world viewBox={ "0 0 " (w) " " (h) } role="img" aria-label="Visitors per country (the table below has the numbers)" {
                        @for (iso, cname, d) in world::COUNTRIES {
                            @let of = |a: &openlens_engine::Audience| a.countries.iter().find(|c| c.0 == *iso).map_or(0, |c| c.1);
                            @let n = of(a);
                            path class={ "c" (step(of(counted))) } d=(d) { title { (cname) ": " (compact(n)) (if n == 1 { " visitor" } else { " visitors" }) } }
                        }
                    }
                    div.legend-scale aria-hidden="true" { span { "fewer" } @for i in 1..=5u8 { i class={ "c" (i) } {} } span { "more visitors" } }
                    @if !a.countries.is_empty() {
                        details.table-view {
                            summary { "As a table" }
                            div.scroll { table { thead { tr { th scope="col" { "Country" } (th_num("All visitors")) (th_num("Share")) } }
                                tbody { @for (iso, n, share) in &countries { tr { th scope="row" { (name(iso)) " " span.muted.small { (iso) } } td.num { (compact(*n)) } td.num { (pct(*share)) } } } } } }
                        }
                    }
                    p.muted.small { "IP geolocation by " a href="https://db-ip.com" { "DB-IP" } " (CC BY 4.0). Map outlines: Natural Earth." }
                }
                div.people-grid {
                    (list("aud-devices", "Devices", devices.clone(), Some("device")))
                    (list("aud-browsers", "Browsers", shares(|a| &a.browsers), Some("browser")))
                    (list("aud-os", "Systems", shares(|a| &a.os), Some("os")))
                    (list("aud-lang", "Languages", shares(|a| &a.languages), None))
                    (list("aud-screens", "Screens", shares(|a| &a.screens), None))
                }
            }
        },
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    fn project() -> ProjectInfo<'static> {
        ProjectInfo {
            id: "d",
            name: "D",
            key: "k",
        }
    }

    #[test]
    fn the_audience_title_is_the_page_title_and_country_names_stay_in_the_map() {
        let a = openlens_engine::Audience {
            countries: vec![("FR".into(), 3), ("DE".into(), 1)],
            devices: vec![("desktop".into(), 3)],
            all_visitors: 4,
            users: 1,
            ..Default::default()
        };
        let html = render(visitors(
            &project(),
            &Board::default(),
            &Filters::default(),
            &a,
            true,
        ));
        let first = html.find("<title>").unwrap();
        let head_title = &html[first..first + html[first..].find("</title>").unwrap()];
        assert!(head_title.contains("All visitors"), "{head_title}");
        // The difference with the board's Active users is said (#1168).
        assert!(
            html.contains("<strong>4</strong> visitors with a page view"),
            "{html}"
        );
        assert!(html.contains("1 of them are users"), "{html}");
        // Countries that are known are not said to be unknown.
        assert!(!html.contains("countries are unknown"), "{html}");
        // The credits, and the map's numbers as a table.
        assert!(html.contains("DB-IP") && html.contains("Natural Earth"));
        assert!(html.contains("As a table"), "{html}");
        // Its place is under Audience.
        assert!(html.contains("href=\"/p/d/audience\">Audience<"), "{html}");
        assert!(!head_title.contains("France") && !head_title.contains("Germany"));
        // Every other <title> is a country's, inside the map.
        let map = html.find("<svg class=\"world\"").unwrap();
        let end = map + html[map..].find("</svg>").unwrap();
        let rest: Vec<usize> = html
            .match_indices("<title>")
            .map(|(i, _)| i)
            .filter(|i| *i != first)
            .collect();
        assert!(!rest.is_empty());
        assert!(
            rest.iter().all(|i| (map..end).contains(i)),
            "a <title> outside the map"
        );
    }

    /// With anonymous users, the counts are averages rounded to whole people, and
    /// the shares are made from the days: one visitor in 100 is 1%, and not 1 of
    /// the 4 of an average day.
    #[test]
    fn the_audience_makes_its_shares_from_the_days() {
        let of = |most: i64, one: i64, all: i64| openlens_engine::Audience {
            countries: vec![("FR".into(), most), ("DE".into(), one)],
            devices: vec![("desktop".into(), most), ("phone".into(), one)],
            all_visitors: all,
            users: all,
            ..Default::default()
        };
        let page = |a: &openlens_engine::Audience| {
            let (p, b, f) = (project(), Board::default(), Filters::default());
            render(visitors(&p, &b, &f, a, true))
        };
        let mut a = of(4, 1, 4);
        a.days = Some(Box::new(of(99, 1, 100)));
        let html = page(&a);
        assert!(
            html.contains("<strong>4</strong> visitors with a page view"),
            "{html}"
        );
        assert!(html.contains("then phone, 1.0%"), "{html}");
        assert!(html.contains(">99%<"), "{html}");
        assert!(!html.contains("25%") && !html.contains(">100%<"), "{html}");
        // Without them, the numbers shown are what the shares are made from.
        let html = page(&of(3, 1, 4));
        assert!(html.contains("then phone, 25%"), "{html}");
    }
}
