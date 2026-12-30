//! Recurring revenue on People › Revenue (#1102, #1357): the end of each
//! month, what moved the last one, the accounts whose amount changed, the
//! features that the accounts that pay more use, and every number, folded.
//! Nothing without a subscription. Numbers only (D-200): a colour here says
//! no "good" and no "bad", a sign says which way.

use super::churn::disclose;
use super::{accounts, money, titled};
use crate::bars::{Column, Part, Step, columns, steps};
use crate::draw::{Tone, ratio, thin_bar};
use crate::rows::{line_title, link_line};
use crate::tables::day_label;
use crate::*;
use openlens_engine::accounts::MIN_USERS;
use openlens_engine::recurring::{Behaviour, InCurrency, Kind, Month, Moved, Recurring};

/// Accounts shown before *All*.
const FIRST: usize = 5;

/// A ratio as a share, or a dash.
fn share(v: Option<f64>) -> Markup {
    html! { @match v { Some(v) => { (pct(v)) }, None => span.muted { "—" } } }
}

/// An amount with its sign: "+320 EUR", "−140 EUR".
fn signed(v: f64, currency: &str) -> String {
    let sign = if v < 0.0 { "−" } else { "+" };
    format!("{sign}{}", money(v.abs(), currency))
}

/// "accounts", or "account" for one.
fn accounts_word(n: i64) -> &'static str {
    if n == 1 { " account" } else { " accounts" }
}

/// The month `2026-12` as `format` writes it: `%b %Y`, `%B`.
fn month(m: &str, format: &str) -> String {
    chrono::NaiveDate::parse_from_str(&format!("{m}-01"), "%Y-%m-%d")
        .map_or_else(|_| m.to_owned(), |d| d.format(format).to_string())
}

/// The last month in a sentence: "December so far".
fn last_words(x: &Month) -> String {
    let name = month(&x.month, "%B");
    if x.partial {
        format!("{name} so far")
    } else {
        name
    }
}

/// What the app takes a month, for the head of the page.
pub(super) fn line(r: &Recurring) -> Markup {
    html! {
        @for (i, c) in r.currencies.iter().enumerate() {
            @if i > 0 { " · " }
            strong { (money(c.now, &c.currency)) } " a month, from " (compact(c.accounts)) (accounts_word(c.accounts))
        }
    }
}

/// The end of each month, one bar each; the one in progress says so.
fn by_month(c: &InCurrency) -> Markup {
    let ends: Vec<(String, String)> = c
        .months
        .iter()
        .map(|x| {
            let name = month(&x.month, "%b");
            let name = if x.partial {
                format!("{name}, so far")
            } else {
                name
            };
            (name, money(x.end, "?"))
        })
        .collect();
    let bars: Vec<Column<'_>> = c
        .months
        .iter()
        .zip(&ends)
        .map(|(x, (name, end))| Column {
            label: name,
            value: end,
            up: vec![Part {
                name: "At the end",
                value: x.end,
                text: end.clone(),
                tone: Tone::Use,
            }],
            down: Vec::new(),
        })
        .collect();
    let id = format!("rec-{}", c.currency.to_lowercase());
    html! {
        section.card aria-labelledby=(id) {
            div.title-row {
                h2 id=(id) { "Recurring revenue (" (c.currency) "), a month" }
                (crate::glossary::bubble(&format!("{id}-about"), "this chart", html! {
                    "What the subscriptions bring in a month, at the end of each calendar month (UTC). Quarterly and yearly amounts are spread over their months; trials and pauses count for nothing."
                }))
            }
            @if let Some(x) = c.months.last() {
                p { strong { (signed(x.end - x.start, &c.currency)) } " in " (last_words(x)) "." }
            }
            (columns(&format!("Recurring revenue at the end of each month, in {}", c.currency), &bars))
        }
    }
}

/// From the start of the last month to its end, one step per kind of change.
fn what_moved(c: &InCurrency) -> Markup {
    let Some(x) = c.months.last() else {
        return html! {};
    };
    let changes = [
        ("New", x.new),
        ("Back", x.resurrected),
        ("More", x.expansion),
        ("Less", -x.contraction),
        ("Left", -x.churned),
    ];
    let went_in: f64 = changes.iter().map(|c| c.1.max(0.0)).sum();
    let went_out: f64 = changes.iter().map(|c| (-c.1).max(0.0)).sum();
    // Where each step starts and ends, and the texts they borrow.
    let mut at = x.start;
    let mut low = x.start.min(x.end);
    let mut moves: Vec<(&str, f64, f64, String)> = Vec::new();
    for (name, by) in changes.into_iter().filter(|c| c.1 != 0.0) {
        // A whole amount without its cents: the texts are side by side.
        let text = signed(by, "?");
        let text = text.strip_suffix(".00").map_or(text.clone(), str::to_owned);
        moves.push((name, at, at + by, text));
        at += by;
        low = low.min(at);
    }
    let (start, end) = (money(x.start, "?"), money(x.end, "?"));
    let end_name = if x.partial { "Now" } else { "End" };
    let whole = |name, value, text| Step {
        name,
        start: None,
        end: value,
        text,
        tone: Tone::Quiet,
    };
    let mut drawn = vec![whole("Start", x.start, start.as_str())];
    drawn.extend(moves.iter().map(|(name, from, to, text)| Step {
        name,
        start: Some(*from),
        end: *to,
        text,
        tone: Tone::Use,
    }));
    drawn.push(whole(end_name, x.end, end.as_str()));
    let said: Vec<String> = drawn
        .iter()
        .map(|s| format!("{} {}", s.name, s.text))
        .collect();
    let id = format!("moved-{}", c.currency.to_lowercase());
    html! {
        section.card aria-labelledby=(id) {
            (titled(&id, &format!("What moved it in {}", last_words(x)), html! {
                "New: never paid before. Back: had stopped, and pays again. More and Less: another plan, other seats or another price. Left: pays nothing any more. The end of a month is the start of the next one."
            }, html! {
                @if !moves.is_empty() {
                    span.muted.small {
                        @if low > 0.0 { "The scale starts near " (money(low, &c.currency)) ", not at zero" }
                        @else { "The scale starts at 0" }
                    }
                }
            }))
            @if moves.is_empty() {
                p.muted { "Nothing moved: " (money(x.end, &c.currency)) " at the start and " (if x.partial { "now" } else { "at the end" }) "." }
            } @else {
                p { (money(went_in, &c.currency)) " came in, " (money(went_out, &c.currency)) " went out." }
                (steps(&format!("In {}: {}", c.currency, said.join(", ")), &drawn))
            }
        }
    }
}

/// Why an account is in the list, in what was recorded: when, and the seats
/// or the plan that changed. Nothing here says that one is the cause.
fn why(m: &Moved) -> String {
    let day = m.at.get(..10).map_or_else(|| m.at.clone(), day_label);
    let plan = |p: &Option<String>| p.clone().filter(|p| !p.is_empty());
    let (now, before) = (plan(&m.plan), plan(&m.plan_before));
    let with_plan = |said: &str| match &now {
        Some(p) => format!("{said} on {day}, plan {p}"),
        None => format!("{said} on {day}"),
    };
    match m.kind {
        Kind::New => with_plan("New"),
        Kind::Back => with_plan("Back"),
        Kind::Left => format!("Left on {day}"),
        Kind::More | Kind::Less => {
            let mut said = Vec::new();
            if let (Some(a), Some(b)) = (m.seats, m.seats_before)
                && a != b
            {
                let n = (a - b).abs();
                said.push(format!(
                    "{n} {} seat{}",
                    if a > b { "more" } else { "fewer" },
                    if n == 1 { "" } else { "s" }
                ));
            }
            if let (Some(a), Some(b)) = (&now, &before)
                && a != b
            {
                said.push(format!("plan {a}, was {b}"));
            }
            said.push(format!("on {day}"));
            let way = if m.kind == Kind::More { "More" } else { "Less" };
            format!("{way}: {}", said.join(", "))
        }
    }
}

/// How many people of the account are active.
fn its_people(m: &Moved) -> String {
    match m.active {
        None => format!("{} known users", compact(m.users)),
        Some(0) => "Nobody active".to_owned(),
        Some(n) => format!("{} of {} active", compact(n), compact(m.users)),
    }
}

/// The accounts whose amount changed in 30 days, the largest change first.
fn who_moved(pid: &str, f: &Filters, c: &InCurrency) -> Markup {
    let most = c.moved.iter().map(|m| m.now).fold(0.0, f64::max);
    let one = |m: &Moved| {
        link_line(
            &accounts::link(pid, f, &m.account),
            html! {
                (line_title(&m.account, &why(m)))
                span.rev-now { span.num { (money(m.now, &c.currency)) } span.sr-only { " a month" } (thin_bar(ratio(m.now, most), Tone::Use)) }
                strong.rev-by { (signed(m.now - m.before, &c.currency)) }
                span.rev-people { (its_people(m)) }
            },
        )
    };
    let (first, rest) = c.moved.split_at(c.moved.len().min(FIRST));
    let id = format!("who-{}", c.currency.to_lowercase());
    let small = &c.moved_small;
    html! {
        section.card aria-labelledby=(id) {
            div.title-row {
                h2 id=(id) { "Accounts that moved" }
                (crate::glossary::bubble(&format!("{id}-about"), "this list", html! {
                    "Accounts that do not pay what they paid 30 days ago, the largest change first. Their active people are those of the last 30 days. An account with fewer than " (MIN_USERS) " known users is never named."
                }))
            }
            @if c.moved.is_empty() {
                p.muted { "No account " @if small.accounts > 0 { "with " (MIN_USERS) " known users or more " } "changed what it pays in 30 days." }
            } @else {
                div.err-heads aria-hidden="true" { span { "Account" } span.rev-now { "A month now" } span.rev-by { "Change" } span.rev-people { "Its people, 30 days" } }
                @for m in first { (one(m)) }
                @if !rest.is_empty() {
                    details.all-lines {
                        summary { "All " (c.moved.len()) }
                        @for m in rest { (one(m)) }
                    }
                }
            }
            @if c.moved_more > 0 { p.muted.small { (c.moved_more) " more moved less, and are not listed." } }
            @if small.accounts > 0 {
                p.muted.small {
                    (compact(small.accounts)) (accounts_word(small.accounts)) " with fewer than " (MIN_USERS) " known users moved too, together from "
                    (money(small.before, &c.currency)) " to " (money(small.now, &c.currency)) " a month."
                }
            }
        }
    }
}

fn months(c: &InCurrency) -> Markup {
    let m = |v: f64| money(v, "?");
    // What was lost, with its sign (never "-0.00").
    let lost = |v: f64| money(if v > 0.0 { -v } else { 0.0 }, "?");
    html! {
        div.scroll { table.plain {
            thead { tr {
                th scope="col" { "Month" }
                (th_num("Start")) (th_num("New")) (th_num("Back")) (th_num("More"))
                (th_num("Less")) (th_num("Lost")) (th_num("End")) (th_num("Paying accounts"))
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

fn every_account(c: &InCurrency) -> Markup {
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

/// The features used by the accounts that pay more, beside those that pay
/// less.
fn behaviour(b: &Behaviour) -> Markup {
    html! {
        section.card aria-labelledby="rec-use-h" {
            div.title-row {
                h2 id="rec-use-h" { "What the accounts that pay more use" }
                (crate::glossary::bubble("rec-use-about", "these counts", html! {
                    "Accounts that paid " (b.days) " days ago and pay more, or less, now; and the features they used since. Counts only: a gap between a few accounts can be chance."
                }))
            }
            @if b.features.is_empty() {
                p.muted { "None of them used a feature of the map." }
            } @else {
                div.scroll { table.plain {
                    thead { tr { th scope="col" { "Feature" } (th_num("Pay more")) (th_num("Pay less")) } }
                    tbody { @for x in &b.features {
                        tr {
                            th scope="row" { span.mono { (x.feature) } }
                            td.num { strong { (compact(x.more)) } " of " (compact(b.accounts_more)) }
                            td.num { strong { (compact(x.less)) } " of " (compact(b.accounts_less)) }
                        }
                    } }
                } }
            }
        }
    }
}

/// Every number of a currency, folded.
fn folded(c: &InCurrency) -> Markup {
    let more = i64::try_from(c.more).unwrap_or(i64::MAX);
    html! {
        (disclose(&format!("Every month ({})", c.currency), "quick ratio, net and gross retention", html! {
            (months(c))
            p.muted.small { "Quick ratio: what came in ÷ what went out. Net retention: what the accounts of the start of the month pay at its end. Gross retention: the same without what they added." }
        }))
        (disclose(&format!("Every account ({})", c.currency), &format!("{}{}", compact(c.accounts), accounts_word(c.accounts)), html! {
            @if !c.by_account.is_empty() { (every_account(c)) }
            @if c.more > 0 { p.muted.small { (compact(more)) " more" (accounts_word(more)) " not listed." } }
            @if c.small.accounts > 0 {
                p.muted.small { (compact(c.small.accounts)) (accounts_word(c.small.accounts)) " with fewer than " (MIN_USERS) " known users, together: " (money(c.small.now, &c.currency)) " a month." }
            }
        }))
    }
}

/// The sections, one set per currency, never added up; nothing without a
/// subscription that paid.
pub(super) fn section(pid: &str, f: &Filters, r: &Recurring) -> Markup {
    if r.currencies.is_empty() {
        return html! {};
    }
    html! {
        @for c in &r.currencies { div.fv-pair { (by_month(c)) (what_moved(c)) } (who_moved(pid, f, c)) }
        @if let Some(b) = &r.behaviour { (behaviour(b)) }
        @if r.behaviour_unread { p.muted.small { "Who is active in these accounts, and the features they use, could not be read. Reload the page to try again." } }
        @for c in &r.currencies { (folded(c)) }
        p.muted.small {
            "From the subscriptions the app's server records, in " (r.environment) "."
            @if r.converted { " Converted with the fixed rates of the feature map." }
            @if r.currencies.len() > 1 { " Currencies are not added up: set rates in the feature map to have one total." }
        }
    }
}
