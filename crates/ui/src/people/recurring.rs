//! Recurring revenue on People › Revenue (#1102): the months with what
//! moved, what each account pays, and the features used by the accounts
//! that pay more against those that pay less. Nothing without a
//! subscription. Numbers only (D-200).

use super::money;
use crate::*;
use openlens_engine::recurring::{Behaviour, InCurrency, Recurring};

/// A ratio as a share, or a dash.
fn share(v: Option<f64>) -> Markup {
    html! { @match v { Some(v) => { (pct(v)) }, None => span.muted { "—" } } }
}

fn months(c: &InCurrency) -> Markup {
    let m = |v: f64| money(v, "?");
    // What was lost, with its sign (never "-0.00").
    let lost = |v: f64| money(if v > 0.0 { -v } else { 0.0 }, "?");
    html! {
        div.scroll { table.plain {
            thead { tr {
                th scope="col" { "Month" }
                (th_num("Start")) (th_num("New")) (th_num("Resurrected")) (th_num("Expansion"))
                (th_num("Contraction")) (th_num("Churned revenue")) (th_num("End")) (th_num("Paying accounts"))
                (th_num("Quick ratio")) (th_num("Net retention")) (th_num("Gross retention"))
            } }
            tbody { @for x in c.months.iter().rev() {
                tr {
                    th scope="row" { (x.month) @if x.partial { " " span.muted.small { "so far" } } }
                    td.num { (m(x.start)) }
                    td.num { (m(x.new)) }
                    td.num { (m(x.resurrected)) }
                    td.num { (m(x.expansion)) }
                    td.num { (lost(x.contraction)) }
                    td.num { (lost(x.churned)) }
                    td.num { strong { (m(x.end)) } }
                    td.num { (compact(x.accounts)) }
                    td.num { @match x.quick_ratio { Some(q) => { (format!("{q:.1}")) }, None => span.muted { "—" } } }
                    td.num { (share(x.net_retention)) }
                    td.num { (share(x.gross_retention)) }
                }
            } }
        } }
    }
}

fn accounts(c: &InCurrency) -> Markup {
    // The trend in words of numbers: what it paid at the end of the first
    // month shown.
    let first = c.months.first().map_or("", |m| m.month.as_str());
    html! {
        div.scroll { table.plain {
            thead { tr {
                th scope="col" { "Account" } th scope="col" { "Plan" } (th_num("Users"))
                (th_num("A month now")) (th_num("A month 30 days ago")) (th_num(&format!("End of {first}")))
            } }
            tbody { @for a in &c.by_account {
                tr {
                    th scope="row" { (a.account) }
                    td { (a.plan.as_deref().unwrap_or("—")) }
                    td.num { (compact(a.users)) }
                    td.num { (money(a.now, &c.currency)) }
                    td.num.muted { (money(a.before, &c.currency)) }
                    td.num.muted { (money(a.trend.first().copied().unwrap_or(0.0), &c.currency)) }
                }
            } }
        } }
    }
}

fn behaviour(b: &Behaviour) -> Markup {
    html! {
        section.card.pad.stack aria-labelledby="rec-use-h" {
            div.section-head { h2 id="rec-use-h" { "Features used by accounts that pay more, and less" } }
            @if b.features.is_empty() { p.muted.small { "None of them used a feature of the map." } }
            @else {
                div.scroll { table.plain {
                    thead { tr {
                        th scope="col" { "Feature" }
                        (th_num(&format!("Of {} that pay more", b.accounts_more)))
                        (th_num(&format!("Of {} that pay less", b.accounts_less)))
                    } }
                    tbody { @for x in &b.features {
                        tr { th scope="row" { span.mono { (x.feature) } } td.num { (compact(x.more)) } td.num { (compact(x.less)) } }
                    } }
                } }
            }
            p.muted.small { "Accounts that paid " (b.days) " days ago and pay more, or less, now; and the features they used since. Counts only: a gap between a few accounts can be chance." }
        }
    }
}

/// The sections, or nothing without a subscription that paid.
pub(super) fn section(r: &Recurring) -> Markup {
    if r.currencies.is_empty() {
        return html! {};
    }
    html! {
        @for c in &r.currencies {
            @let id = format!("rec-{}", c.currency.to_lowercase());
            section.card.pad.stack aria-labelledby=(id) {
                div.section-head {
                    h2 id=(id) { "Recurring revenue (" (c.currency) ")" }
                    span.muted.small { (money(c.now, &c.currency)) " a month · " (compact(c.accounts)) (if c.accounts == 1 { " account" } else { " accounts" }) }
                }
                (months(c))
                @if !c.by_account.is_empty() { (accounts(c)) }
                @if c.more > 0 { p.muted.small { (compact(i64::try_from(c.more).unwrap_or(i64::MAX))) (if c.more == 1 { " more account" } else { " more accounts" }) " not listed." } }
                @if c.small.accounts > 0 {
                    p.muted.small { (compact(c.small.accounts)) (if c.small.accounts == 1 { " account" } else { " accounts" }) " with fewer than 3 known users, together: " (money(c.small.now, &c.currency)) " a month." }
                }
            }
        }
        @if let Some(b) = &r.behaviour { (behaviour(b)) }
        @if r.behaviour_unread { p.muted.small { "The features these accounts use could not be read. Reload the page to try again." } }
        p.muted.small {
            "From the subscriptions the app's server records, in " (r.environment) ", per calendar month (UTC). Quarterly and yearly amounts are spread over their months; trials and pauses count for nothing. Quick ratio: what was won ÷ what was lost."
            @if r.converted { " Converted with the fixed rates of the feature map." }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use openlens_engine::recurring::Month;

    #[test]
    fn the_months_show_and_without_a_subscription_nothing_does() {
        assert!(section(&Recurring::default()).into_string().is_empty());
        let r = Recurring {
            environment: "production".into(),
            currencies: vec![InCurrency {
                currency: "EUR".into(),
                now: 60.0,
                accounts: 2,
                months: vec![Month {
                    month: "2026-05".into(),
                    partial: true,
                    start: 50.0,
                    new: 20.0,
                    churned: 10.0,
                    end: 60.0,
                    accounts: 2,
                    quick_ratio: Some(2.0),
                    net_retention: Some(0.8),
                    gross_retention: Some(0.8),
                    ..Month::default()
                }],
                ..InCurrency::default()
            }],
            ..Recurring::default()
        };
        let html = section(&r).into_string();
        assert!(html.contains("Recurring revenue (EUR)"), "{html}");
        assert!(
            html.contains("2026-05") && html.contains("so far"),
            "{html}"
        );
        assert!(
            html.contains("-10.00") && html.contains("60.00 EUR"),
            "{html}"
        );
        assert!(!html.contains(" style="), "{html}");
        // One account is not "1 accounts".
        assert!(html.contains("2 accounts"), "{html}");
        let mut one = r;
        one.currencies[0].accounts = 1;
        let html = section(&one).into_string();
        assert!(html.contains("1 account<"), "{html}");
    }
}
