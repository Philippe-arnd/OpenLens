//! People › Revenue (#231, #1357): the subscriptions first, then the amounts
//! carried by success events, which take the top without subscriptions.

use openlens_engine::Revenue;
use openlens_engine::recurring::Recurring;

use super::{card, money, plain_tile, recurring};
use crate::board::barcell;
use crate::*;

/// What the page shows.
#[derive(Debug, Clone, Copy, Default)]
pub struct RevenueView<'a> {
    /// The amounts of success events, last 30 days; none without one.
    pub payments: Option<&'a Revenue>,
    /// The subscriptions; none when none ever paid.
    pub recurring: Option<&'a Recurring>,
    /// The subscriptions could not be read.
    pub recurring_unread: bool,
}

/// What the app takes, by subscription and by payment.
pub fn revenue(
    p: &ProjectInfo<'_>,
    w: &openlens_engine::WithAside,
    f: &Filters,
    v: &RevenueView<'_>,
) -> Markup {
    let b = &w.home;
    // The amounts may be older than the rest of the page (D-266): a first
    // payment may have come since.
    let counted = html! {
        (crate::board::behind_lines(b, &f.tz))
        @if let Some(at) = b.long_computed_at { (crate::board::long_line(at, &[], &f.tz)) }
    };
    let subscribed = v.recurring.is_some();
    layout_in(
        "Revenue",
        Some(p),
        context_bar(p.id, b, f, "/revenue", false),
        html! {
            (page_head(&PageHead {
                title: "Revenue",
                about: Some(html! {
                    "What subscriptions bring in a month, from what the app's server records, and the amounts carried by success events (" code { "revenue" } " or " code { "value" } ", with an optional " code { "currency" } ")."
                    @if f.role.is_some() || f.release.is_some() { " Subscriptions are those of accounts: a role or a release does not change them." }
                }),
                line: html! {
                    @match (v.recurring, v.payments) {
                        (Some(r), _) => (recurring::line(r)),
                        (None, Some(r)) => (taken(r)),
                        (None, None) if v.recurring_unread => { "Part of this page could not be read." }
                        (None, None) => { "No payment in " (f.environment) " yet" }
                    }
                },
                actions: html! {},
            }))
            div.board.people {
                @if v.recurring_unread {
                    p.alert role="alert" { "The subscriptions could not be read now. Reload the page to try again." }
                }
                @if let Some(r) = v.recurring { (recurring::section(p.id, f, r)) }
                (crate::board::moved::plans(w))
                @match v.payments {
                    Some(r) => { (counted) (payments(r)) },
                    None if subscribed => {}
                    None => { (counted) @if !v.recurring_unread { (nothing_yet(p.id)) } }
                }
            }
        },
    )
}

/// The payments of the last 30 days in one line.
fn taken(r: &Revenue) -> Markup {
    html! {
        @for (i, m) in r.totals.iter().enumerate() {
            @if i > 0 { " · " }
            strong { (money(m.total, &m.currency)) } " from " (compact(m.orders)) (if m.orders == 1 { " payment" } else { " payments" })
        }
        " in the last 30 days"
    }
}

/// One explained empty state (#544): which event, with the snippet.
fn nothing_yet(pid: &str) -> Markup {
    html! {
        section.card.empty aria-labelledby="no-revenue" {
            (crate::tables::empty_art())
            div {
                h2 id="no-revenue" { "No payment recorded yet" }
                p { "Revenue comes from a feature's success event that carries an amount in " code { "revenue" } " (or " code { "value" } "), with an optional " code { "currency" } ". Send it from the app when the payment succeeds:" }
                pre.copy { code { "openlens.track(\"order_paid\", { revenue: 49, currency: \"EUR\" });" } }
                p { "Then declare " code { "order_paid" } " as that feature's success event in the feature map." }
                div.actions { a.btn.primary href={ "/p/" (pid) "/map" } { "Open the feature map" } }
            }
        }
    }
}

/// The amounts of success events: a tile per currency, then by feature, role
/// and release.
fn payments(r: &Revenue) -> Markup {
    html! {
        section.key-numbers.stack aria-labelledby="rev-payments" {
            h2 id="rev-payments" { "Payments, last 30 days" }
            div.kpis {
                @for m in &r.totals {
                    (plain_tile(&format!("Revenue ({})", m.currency), html! { (money(m.total, &m.currency)) },
                        format!("{} orders · {} payers · {} per active user", compact(m.orders), compact(m.payers), money(m.per_active_user, &m.currency))))
                }
            }
        }
        @if r.totals.len() > 1 { p.muted.small { "Currencies are not summed. Set " code { "revenue: { currency: EUR, rates: { USD: 0.92 } }" } " in the feature map to show one total." } }
        @if r.converted { p.muted.small { "Converted into the display currency with the fixed rates of the feature map." } }
        @if r.partial { p.muted.small { "Some roles or releases are missing from the tables below: there are more of them than one read returns. The totals and the features count every payment." } }
        div.people-grid {
            (split("rev-feature", "By feature", &r.by_feature, r))
            (split("rev-role", "By role", &r.by_role, r))
            (split("rev-release", "By release", &r.by_release, r))
        }
    }
}

/// A breakdown: each amount as a bar, the share of its currency's total.
fn split(id: &str, title: &str, rows: &[(String, String, f64)], r: &Revenue) -> Markup {
    let of = |cur: &str| {
        r.totals
            .iter()
            .find(|m| m.currency == cur)
            .map_or(1.0, |m| m.total)
    };
    let body = html! {
        @if rows.is_empty() { p.muted.small { "Nothing yet." } }
        @else {
            // Beside two others it can be too narrow for its lines: the
            // keyboard scrolls it too. Its name is not the one of the card.
            div.scroll role="region" aria-label={ (title) ", amounts" } tabindex="0" { table.share-bars { tbody { @for (k, c, v) in rows {
                tr {
                    th scope="row" { span.mono { (k) } }
                    td.bar { (barcell(if of(c) > 0.0 { *v / of(c) } else { 0.0 })) }
                    td.num { (money(*v, c)) }
                }
            } } } }
        }
    };
    card(id, title, html! {}, body)
}
