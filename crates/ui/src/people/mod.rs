//! The People screens (#550): Audience, Retention (#619), Churn,
//! Acquisition and Revenue,
//! built from the board's v2 parts (KPI tiles, bar cells, the lead card,
//! table cards and disclosures). Moved out of `audience.rs`, which keeps
//! Feature flow and Uptime.

use crate::board::{Kpi, barcell, kpi_tile};
use crate::*;

mod accounts;
mod acquisition;
mod audience;
mod churn;
mod churn_compare;
mod moves;
mod quiet;
mod recurring;
mod retention;
mod teams;
mod usage;
mod visitors;
pub use accounts::{AccountsView, accounts};
pub use acquisition::acquisition;
pub use audience::{AudienceAsk, AudienceView, Counted, audience};
pub use churn::*;
pub use quiet::{HOLDOUT_FIELD, QUIET_DAYS};
pub use retention::*;
pub use visitors::visitors;

#[cfg(test)]
mod acquisition_tests;
#[cfg(test)]
mod churn_tests;
#[cfg(test)]
mod quiet_tests;
#[cfg(test)]
mod tests;

/// Of the `n` days that start on `from`, those that `days` holds.
fn came_on(days: &[String], from: chrono::NaiveDate, n: i64) -> Vec<bool> {
    let mut came = vec![false; usize::try_from(n).unwrap_or(0)];
    for day in days
        .iter()
        .filter_map(|d| d.parse::<chrono::NaiveDate>().ok())
    {
        let at = usize::try_from((day - from).num_days()).ok();
        if let Some(c) = at.and_then(|i| came.get_mut(i)) {
            *c = true;
        }
    }
    came
}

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
            graded: None,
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
    b: &Board,
    f: &Filters,
    r: Option<&openlens_engine::Revenue>,
    subscriptions: Option<&openlens_engine::recurring::Recurring>,
) -> Markup {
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
