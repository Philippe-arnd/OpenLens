//! The People screens (#550): Audience, Retention (#619), Churn,
//! Acquisition and Revenue,
//! built from the board's v2 parts (KPI tiles, bar cells, the lead card,
//! table cards and disclosures). Moved out of `audience.rs`, which keeps
//! Feature flow and Uptime.

use crate::board::{Kpi, barcell, kpi_tile};
use crate::tables::{Col, TableCard};
use crate::*;

mod accounts;
mod churn;
mod recurring;
mod retention;
mod teams;
mod usage;
pub use churn::*;
pub use retention::*;

#[cfg(test)]
mod tests;

/// A People page's head: its title and one line under it.
fn head(title: &str, line: Markup) -> Markup {
    html! {
        div.page-head { div { h1 { (title) } p { (line) } } }
    }
}

/// The key numbers of a page, as the board's tiles.
fn key_numbers(tiles: Markup) -> Markup {
    html! {
        section.key-numbers aria-labelledby="kpi-h" {
            h2.eyebrow id="kpi-h" { "Key numbers" }
            div.kpis { (tiles) }
        }
    }
}

/// A tile that leads nowhere else: the page is its detail.
fn plain_tile(label: &str, value: Markup, sub: String) -> Markup {
    kpi_tile(
        None,
        label,
        Kpi {
            value,
            more: None,
            sub,
            moved: None,
        },
    )
}

/// Rows of (value, count) as bar cells, each the share of `of`, with the
/// count after it.
fn share_rows<'a>(rows: impl IntoIterator<Item = &'a (String, i64)>, of: f64) -> Markup {
    let of = of.max(1.0);
    bar_rows(rows.into_iter().map(|(v, n)| (v, *n, *n as f64 / of)))
}

/// Rows of (value, count, share).
fn bar_rows<'a>(rows: impl IntoIterator<Item = (&'a String, i64, f64)>) -> Markup {
    html! {
        div.scroll { table.share-bars { tbody { @for (v, n, share) in rows {
            tr {
                th scope="row" { (v) }
                td.bar { (barcell(share)) }
                td.num.muted { (compact(n)) }
            }
        } } } }
    }
}

/// A card: a title (`id` names it) and a body.
fn card(id: &str, title: &str, aside: Markup, body: Markup) -> Markup {
    html! {
        section.card.pad.stack aria-labelledby=(id) {
            div.section-head { h2 id=(id) { (title) } (aside) }
            (body)
        }
    }
}

/// One of the lists of an audience: (value, visitors).
type Rows = fn(&openlens_engine::Audience) -> &[(String, i64)];

/// Who comes (#225), logged in or not (#1168, D-193): the key numbers and
/// a world map of the visitors per country, then devices, browsers, systems, languages and screens,
/// and the accounts' health when the app sends `account` (#719).
pub fn audience(
    p: &ProjectInfo<'_>,
    b: &Board,
    f: &Filters,
    a: &openlens_engine::Audience,
    geo: bool,
    accounts: Option<&openlens_engine::accounts::Accounts>,
    home: &FromHome<openlens_engine::WithAside>,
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
    let tiles = html! {
        (plain_tile("All visitors", html! { (compact(a.all_visitors)) }, format!("with a page view, last 30 days; {} of them users", compact(a.users))))
        (plain_tile("Countries", html! { (a.countries.len()) },
            (if geo { "with at least one visitor" } else { "the country database is not installed" }).to_owned()))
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
        "Audience",
        Some(p),
        context_bar(p.id, b, f, "/audience", false),
        html! {
            div.board.people {
                (head("Audience", html! { (compact(a.all_visitors)) " visitors with a page view in the last 30 days, logged in or not, in " strong { (f.environment) } ". " (compact(a.users)) " of them are users: the board's " em { "Active people" } " counts users only, over its own period. IP addresses are used for the country and never stored." }))
                (key_numbers(tiles))
                section.card.pad.stack aria-labelledby="map-h" {
                    div.section-head { h2 id="map-h" { "Where they are" } }
                    @if !geo { p.small.muted { "The country database is not installed on this server (it ships in the Docker image; see the deploy guide), so countries are unknown." } }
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
                @if let Some(x) = accounts { (accounts::section(p.id, f, x)) (teams::section(x)) }
                (crate::board::moved::audience(home))
            }
        },
    )
}

/// What Acquisition can group by: (query value, label).
const DIMS: [(&str, &str); 4] = [
    ("channel", "Channel"),
    ("source", "Source"),
    ("campaign", "Campaign"),
    ("referrer", "Referrer"),
];

/// Where users come from (#226), ranked by the share reaching the value
/// moment, not by visits.
pub fn acquisition(
    p: &ProjectInfo<'_>,
    b: &Board,
    f: &Filters,
    rows: &[openlens_engine::AcquisitionRow],
    by: &str,
    last: bool,
    home: &FromHome<openlens_engine::WithAside>,
) -> Markup {
    let touch = if last { "last" } else { "first" };
    // A tab keeps the page's filters (environment, role, release, team).
    let tab = |by: &str, touch: &str| {
        detail_url(
            p.id,
            &format!("/acquisition?by={}&touch={touch}", url_enc(by)),
            f,
        )
    };
    let dim = DIMS.iter().find(|d| d.0 == by).map_or("Channel", |d| d.1);
    let total: i64 = rows.iter().map(|r| r.users).sum();
    let sum = |g: fn(&openlens_engine::AcquisitionRow) -> i64| rows.iter().map(g).sum::<i64>();
    let share = |part: i64, of: i64| part as f64 / of.max(1) as f64;
    // The one that brought the most users. The rows come by the share that
    // reached value, so a tie goes to the better one, which is before.
    let top = rows.iter().rev().max_by_key(|r| r.users);
    // Anonymous visitors never linked are not users (#708): their columns
    // show only when the project has some.
    let visitors = openlens_engine::never_linked(rows);
    let signed_up = sum(|r| r.signed_up);
    let signup_rate = share(signed_up, sum(|r| r.visitor_days) + signed_up);
    let tiles = html! {
        (plain_tile("Users acquired", html! { (compact(total)) }, format!("by {touch} touch, last 90 days")))
        (plain_tile("Reached value", html! { (pct(share(sum(|r| r.reached), total))) }, "reached a success event".to_owned()))
        (plain_tile("Came back", html! { (pct(share(sum(|r| r.returned), total))) }, "active on two days or more".to_owned()))
        @if visitors > 0 {
            (plain_tile("Signup rate", html! { (pct(signup_rate)) },
                format!("{} signups for {} visitors never linked (a lower bound)", compact(signed_up), compact(visitors))))
        }
        @if let Some(r) = top {
            (plain_tile(&format!("Top {}", dim.to_lowercase()), html! { (r.value) small { (pct(r.value_rate())) } },
                format!("of its {} users reached value", compact(r.users))))
        }
    };
    let mut cols = vec![Col::Shown(dim), Col::Num("Users")];
    if visitors > 0 {
        cols.extend([Col::Num("Visitors"), Col::Num("Signup rate")]);
    }
    cols.extend([
        Col::Shown("Reached value"),
        Col::Num("Came back"),
        Col::Num("Churned"),
    ]);
    let body = html! {
        @for r in rows {
            tr {
                th scope="row" { span.mono { (r.value) } }
                td.num { (compact(r.users)) span.muted.small { " · " (pct(share(r.users, total))) } }
                @if visitors > 0 {
                    td.num { (compact(r.visitors)) }
                    td.num title={ (compact(r.signed_up)) " signed up" } { (pct(r.signup_rate)) }
                }
                td.bar { (barcell(r.value_rate())) }
                td.num { (pct(share(r.returned, r.users))) }
                td.num { @if r.judged > 0 { (pct(share(r.churned, r.judged))) } @else { span.muted { "—" } } }
            }
        }
    };
    layout_in(
        "Acquisition",
        Some(p),
        context_bar(
            p.id,
            b,
            f,
            &format!("/acquisition?by={by}&touch={touch}"),
            false,
        ),
        html! {
            div.board.people {
                (head("Where users come from", html! { "Last 90 days, " strong { (f.environment) } ", by " (if last { "last touch (direct visits don't count)" } else { "first touch" }) ". Ranked by the share that reaches the value moment, not by visits." }))
                div.people-tabs {
                    nav.section-tabs aria-label="Group by" {
                        @for (k, l) in DIMS {
                            a href=(tab(k, touch)) aria-current=[(k == by).then_some("page")] { (l) }
                        }
                    }
                    nav.section-tabs aria-label="Touch" {
                        a href=(tab(by, "first")) aria-current=[(!last).then_some("page")] { "First touch" }
                        a href=(tab(by, "last")) aria-current=[last.then_some("page")] { "Last touch" }
                    }
                }
                @if rows.is_empty() {
                    section.card.empty aria-labelledby="no-landing" {
                        (crate::tables::empty_art())
                        div {
                            h2 id="no-landing" { "No landing with a channel yet" }
                            p { "The SDK sends the referrer and the campaign parameters on the first page view of a visit (SDK builds from 2026-11-23 on)." }
                        }
                    }
                } @else {
                    (key_numbers(tiles))
                    (TableCard {
                        label: "Where users come from",
                        head: html! { h2 { "By " (dim.to_lowercase()) } span.muted.small { (rows.len()) " rows" } },
                        cols: &cols,
                        body,
                        foot: html! { div.pad { p.muted.small {
                            "Users: identified people. Reached value: a success event of the feature map (any feature use when none is declared). Came back: active on two days or more. Churned: of the users first seen before the churn window, those inactive for longer than it now."
                            @if visitors > 0 { " Visitors: anonymous visitors never linked to a user. Signup rate: users who signed up in the 90 days ÷ (visitors + those users), a lower bound (a signup on another device leaves no link)." }
                            @if rows.iter().any(|r| r.visitors_average.is_some()) { " " (openlens_engine::SIGNED_IN_ANONYMOUSLY) }
                        } } },
                    }.render())
                }
                (crate::board::moved::acquisition(home))
            }
        },
    )
}

/// An amount with its currency, rounded to the unit above 100.
pub fn money(v: f64, cur: &str) -> String {
    let n = if v.abs() >= 100.0 {
        format!("{v:.0}")
    } else {
        format!("{v:.2}")
    };
    if cur == "?" { n } else { format!("{n} {cur}") }
}

/// Revenue on success events (#231), and recurring revenue when the app's
/// server records its subscriptions (#1102).
pub fn revenue(
    p: &ProjectInfo<'_>,
    w: &openlens_engine::WithAside,
    f: &Filters,
    r: Option<&openlens_engine::Revenue>,
    subscriptions: Option<&openlens_engine::recurring::Recurring>,
) -> Markup {
    let b = &w.home;
    // A breakdown: each amount as a bar, the share of its currency's total.
    let table =
        |id: &str, title: &str, rows: &[(String, String, f64)], r: &openlens_engine::Revenue| {
            let of = |cur: &str| {
                r.totals
                    .iter()
                    .find(|m| m.currency == cur)
                    .map_or(1.0, |m| m.total)
            };
            let body = html! {
                @if rows.is_empty() { p.muted.small { "Nothing yet." } }
                @else {
                    div.scroll { table.share-bars { tbody { @for (k, c, v) in rows {
                        tr {
                            th scope="row" { span.mono { (k) } }
                            td.bar { (barcell(if of(c) > 0.0 { *v / of(c) } else { 0.0 })) }
                            td.num { (money(*v, c)) }
                        }
                    } } } }
                }
            };
            card(id, title, html! {}, body)
        };
    // The amounts may be older than the rest of the page (D-266): a first
    // payment may have come since.
    let counted = html! {
        (crate::board::behind_lines(b, &f.tz))
        @if let Some(at) = b.long_computed_at { (crate::board::long_line(at, &[], &f.tz)) }
    };
    layout_in(
        "Revenue",
        Some(p),
        context_bar(p.id, b, f, "/revenue", false),
        html! {
            div.board.people {
                (head("Revenue", html! { "Amounts carried by success events (" code { "revenue" } " or " code { "value" } ", with an optional " code { "currency" } "), last 30 days, " strong { (f.environment) } "." }))
                @if let Some(x) = subscriptions { (recurring::section(x)) }
                (crate::board::moved::plans(w))
                @match r {
                    None if subscriptions.is_some() => {}
                    // One explained empty state (#544): which event, with the snippet.
                    None => {
                        (counted)
                        section.card.empty aria-labelledby="no-revenue" {
                            (crate::tables::empty_art())
                            div {
                                h2 id="no-revenue" { "No payment recorded yet" }
                                p { "Revenue comes from a feature's success event that carries an amount in " code { "revenue" } " (or " code { "value" } "), with an optional " code { "currency" } ". Send it from the app when the payment succeeds:" }
                                pre.copy { code { "openlens.track(\"order_paid\", { revenue: 49, currency: \"EUR\" });" } }
                                p { "Then declare " code { "order_paid" } " as that feature's success event in the feature map." }
                                div.actions { a.btn.primary href={ "/p/" (p.id) "/map" } { "Open the feature map" } }
                            }
                        }
                    },
                    Some(r) => {
                        (counted)
                        (key_numbers(html! {
                            @for m in &r.totals {
                                (plain_tile(&format!("Revenue ({})", m.currency), html! { (money(m.total, &m.currency)) },
                                    format!("{} orders · {} payers · {} per active user", compact(m.orders), compact(m.payers), money(m.per_active_user, &m.currency))))
                            }
                        }))
                        @if r.totals.len() > 1 { p.muted.small { "Currencies are not summed. Set " code { "revenue: { currency: EUR, rates: { USD: 0.92 } }" } " in the feature map to show one total." } }
                        @if r.converted { p.muted.small { "Converted into the display currency with the fixed rates of the feature map." } }
                        @if r.partial { p.muted.small { "Some roles or releases are missing from the tables below: there are more of them than one read returns. The totals and the features count every payment." } }
                        div.people-grid {
                            (table("rev-feature", "By feature", &r.by_feature, r))
                            (table("rev-role", "By role", &r.by_role, r))
                            (table("rev-release", "By release", &r.by_release, r))
                        }
                    }
                }
            }
        },
    )
}
