//! People › Acquisition (#226, #1355): from a visit to a habit for the whole
//! project, then the places that people come from, one line each.

use openlens_engine::ranges::Range;
use openlens_engine::{AcquisitionReport, AcquisitionRow, AcquisitionSteps, MAX_LANDING_PAGES};

use crate::draw::{Tone, thin_bar};
use crate::feature_line::ring;
use crate::rows::{Choice, ListLine, line_title, list_line, pills, segmented};
use crate::*;

/// What the list can be grouped by: (query value, label, a value the landing
/// did not give). The last two have no choice of their own, and keep their
/// address.
const DIMS: [(&str, &str, &str); 5] = [
    ("channel", "Channel", "Not known"),
    ("campaign", "Campaign", "No campaign"),
    ("page", "First page", "Not known"),
    ("source", "Source", "No source"),
    ("referrer", "Site", "No site"),
];

/// Choices always offered.
const OFFERED: usize = 3;

/// Lines shown before *All*.
const FIRST: usize = 10;

/// A channel in plain words, as the server names it otherwise.
fn channel(key: &str) -> &str {
    match key {
        "search" => "Search engines",
        "direct" => "Direct",
        "paid" => "Ads",
        "referral" => "Other sites",
        "email" => "Email",
        "social" => "Social",
        "ai" => "AI assistants",
        "internal" => "Your own sites",
        other => other,
    }
}

/// The name of a row grouped by `by`.
fn name<'a>(by: &str, r: &'a AcquisitionRow) -> &'a str {
    match by {
        "channel" => channel(&r.value),
        _ if r.value == "(none)" || r.value.is_empty() => {
            DIMS.iter().find(|d| d.0 == by).map_or("Not known", |d| d.2)
        }
        _ => &r.value,
    }
}

fn share(part: i64, of: i64) -> f64 {
    part as f64 / of.max(1) as f64
}

/// Where people come from, and which places bring people who stay.
pub fn acquisition(
    p: &ProjectInfo<'_>,
    b: &Board,
    f: &Filters,
    report: &AcquisitionReport,
    by: &str,
    last: bool,
) -> Markup {
    let touch = if last { "last" } else { "first" };
    let steps = &report.steps;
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
            (page_head(&PageHead {
                title: "Acquisition",
                about: Some(html! { "Where people come from, and which places bring people who stay." }),
                line: html! { strong { (compact(steps.accounts)) } (if steps.accounts == 1 { " account" } else { " accounts" }) " created in the last 90 days" },
                actions: html! {},
            }))
            div.board.people {
                @if report.rows.is_empty() {
                    section.card.empty aria-labelledby="no-landing" {
                        (crate::tables::empty_art())
                        div {
                            h2 id="no-landing" { "No landing with a channel yet" }
                            p { "The SDK sends the referrer and the campaign parameters on the first page view of a visit (SDK builds from 2026-11-23 on)." }
                        }
                    }
                } @else {
                    (habit(p.id, f, steps, by_day(report)))
                    (places(p.id, f, report, by, last))
                }
            }
        },
    )
}

/// The project counts visitors by the day, since some users are anonymous.
fn by_day(report: &AcquisitionReport) -> bool {
    report.rows.iter().any(|r| r.visitors_average.is_some())
}

/// One of the four steps: its name, how many, its share and what it is a
/// share of.
struct Stage<'a> {
    name: &'a str,
    n: i64,
    share: Option<f64>,
    note: String,
}

/// The four steps. They follow each other only when the visitors and the
/// accounts are the same people: not when visitors are an average day or
/// have an id of one day.
fn habit(pid: &str, f: &Filters, s: &AcquisitionSteps, by_day: bool) -> Markup {
    let follow = !by_day && !s.cookieless;
    let of_accounts = |n: i64| (s.accounts > 0).then(|| share(n, s.accounts));
    let accounts = |rate: Option<f64>| match rate {
        Some(v) => format!("{} of the accounts", pct(v)),
        None => "No account in this period".to_owned(),
    };
    let created = if s.cookieless {
        "No share: see the note".to_owned()
    } else if s.visitors + s.accounts == 0 {
        "Nobody in this period".to_owned()
    } else if by_day {
        format!("{} of the visitors, counted day by day", pct(s.signup_rate))
    } else {
        format!("{} of the visitors", pct(s.signup_rate))
    };
    let (success, back) = (of_accounts(s.first_success), of_accounts(s.came_back));
    let stages = [
        Stage {
            name: "Visitors",
            n: s.visitors,
            share: None,
            note: if by_day {
                "On an average day, not logged in".to_owned()
            } else {
                "Not logged in, or before they were".to_owned()
            },
        },
        Stage {
            name: "Accounts created",
            n: s.accounts,
            share: follow.then_some(s.signup_rate),
            note: created,
        },
        Stage {
            name: "First success",
            n: s.first_success,
            share: success,
            note: accounts(success),
        },
        Stage {
            name: "Came back",
            n: s.came_back,
            share: back,
            note: accounts(back),
        },
    ];
    html! {
        section.card aria-labelledby="acq-habit" {
            div.title-row {
                h2 id="acq-habit" { "From a visit to a habit" }
                (crate::glossary::bubble("acq-habit-about", "these steps", html! {
                    "First success: they reached a success event of the feature map at least once (any use of a feature when the map declares none). Came back: active on two days or more. Both are counted among the accounts created. Visitors is a lower bound: a visit on another device is not linked to the account."
                }))
            }
            ol.acq-steps.joined[follow] {
                @for (i, x) in stages.iter().enumerate() {
                    li {
                        span { (x.name) }
                        strong.num { (compact(x.n)) }
                        @if let Some(v) = x.share { (thin_bar(v, Tone::Use)) }
                        span.muted.small { (x.note) }
                        @if follow && i + 1 < stages.len() { (icon("right")) }
                    }
                }
            }
            @if s.cookieless {
                p.muted.small { "Without cookies, a visitor gets a new id every day and is never linked to the account they create, so there is no share of visitors. Somebody who comes on two days counts twice." }
            }
            @if s.accounts_without_landing > 0 {
                p.muted.small {
                    (compact(s.accounts_without_landing)) " of the accounts created "
                    (if s.accounts_without_landing == 1 { "has" } else { "have" })
                    " no known first page: they count here, and are in no line below."
                }
            }
            p { a href=(super::lifecycle::link(pid, f, "")) { "See every step" } }
        }
    }
}

/// The best and the worst share of first success, when their 95% ranges do
/// not meet.
fn extremes(rows: &[AcquisitionRow]) -> Option<(&AcquisitionRow, &AcquisitionRow)> {
    let some = || rows.iter().filter(|r| r.users > 0);
    let order = |a: &&AcquisitionRow, b: &&AcquisitionRow| {
        a.value_rate()
            .total_cmp(&b.value_rate())
            .then(a.users.cmp(&b.users))
    };
    let high = some().max_by(order)?;
    let low = some().min_by(|a, b| {
        a.value_rate()
            .total_cmp(&b.value_rate())
            .then(b.users.cmp(&a.users))
    })?;
    let (above, below) = (
        Range::of(high.reached, high.users)?,
        Range::of(low.reached, low.users)?,
    );
    (above.low > below.high).then_some((high, low))
}

/// The places, the most people first.
fn places(pid: &str, f: &Filters, report: &AcquisitionReport, by: &str, last: bool) -> Markup {
    // They come by their share, so on equal people the better one is first.
    let mut rows: Vec<&AcquisitionRow> = report.rows.iter().collect();
    rows.sort_by(|a, b| {
        b.users
            .cmp(&a.users)
            .then(b.value_rate().total_cmp(&a.value_rate()))
            .then(b.visitors.cmp(&a.visitors))
    });
    let most = rows.first().map_or(0, |r| r.users);
    let linked = !report.steps.cookieless;
    let one = |r: &AcquisitionRow| line(by, r, most, linked);
    let (first, rest) = rows.split_at(rows.len().min(FIRST));
    let dim = DIMS.iter().find(|d| d.0 == by).map_or("Channel", |d| d.1);
    html! {
        section.card aria-labelledby="acq-places" {
            div.title-row {
                h2 id="acq-places" { "Where they come from" }
                (crate::glossary::bubble("acq-places-about", "this list", html! {
                    "By the " (if last { "last visit that was not direct" } else { "first visit" }) " of each person. People: those who are logged in, whenever their account was created. First success and came back are shares of them. Open a line for the visitors, the accounts created and those who left."
                }))
            }
            @if let Some((high, low)) = extremes(&report.rows) {
                p {
                    "First success: " (high.reached) " of " (high.users) " people from " strong { (name(by, high)) } ", "
                    (low.reached) " of " (low.users) " from " strong { (name(by, low)) } "."
                }
            }
            (choices(pid, f, by, last))
            div.err-heads aria-hidden="true" {
                span { (dim) } span.acq-n { "People" } span.acq-ring { "First success" } span.acq-back { "Came back" }
            }
            @for r in first { (one(r)) }
            @if !rest.is_empty() {
                details.all-lines {
                    summary { "All " (rows.len()) }
                    @for r in rest { (one(r)) }
                }
            }
            @if report.more_pages { p.muted.small { "The " (MAX_LANDING_PAGES) " pages that brought the most people." } }
            @if by_day(report) { p.muted.small { (openlens_engine::SIGNED_IN_ANONYMOUSLY) } }
        }
    }
}

/// What the list is grouped by, and by which visit. A choice keeps the
/// filters of the page.
fn choices(pid: &str, f: &Filters, by: &str, last: bool) -> Markup {
    let to = |by: &str, last: bool| {
        let touch = if last { "last" } else { "first" };
        crate::explore::filtered_href(pid, "/acquisition", f, &[("by", by), ("touch", touch)])
    };
    // One without a choice of its own shows while it is in use.
    let dims: Vec<(&str, &str, String)> = DIMS
        .iter()
        .enumerate()
        .filter(|(i, d)| *i < OFFERED || d.0 == by)
        .map(|(_, d)| (d.0, d.1, to(d.0, last)))
        .collect();
    let dims: Vec<Choice<'_>> = dims
        .iter()
        .map(|(key, label, href)| Choice {
            label,
            count: None,
            href,
            on: *key == by,
        })
        .collect();
    let visits = [to(by, false), to(by, true)];
    let visits = [("First visit", false), ("Last visit", true)]
        .into_iter()
        .zip(&visits)
        .map(|((label, of), href)| Choice {
            label,
            count: None,
            href,
            on: of == last,
        })
        .collect::<Vec<_>>();
    html! {
        div.list-tools { (pills("Group by", &dims)) (segmented("Which visit", &visits)) }
    }
}

/// The names behind a channel, as one muted text.
fn behind(by: &str, r: &AcquisitionRow) -> String {
    if by != "channel" {
        return String::new();
    }
    if r.names.is_empty() && r.value == "direct" {
        return "Address typed, or not known".to_owned();
    }
    let names: Vec<String> = r
        .names
        .iter()
        .map(|n| {
            if n.kind == "campaign" {
                format!("Campaign {}", n.name)
            } else {
                n.name.clone()
            }
        })
        .collect();
    names.join(", ")
}

/// One place: how many people, their first success, how many came back;
/// open, the visitors, the accounts, who left and the names.
fn line(by: &str, r: &AcquisitionRow, most: i64, linked: bool) -> Markup {
    let some = r.users > 0;
    let mut facts = vec![
        ("Visitors never linked", html! { (compact(r.visitors)) }),
        ("Accounts created", html! { (compact(r.signed_up)) }),
    ];
    if linked && r.visitors + r.signed_up > 0 {
        facts.push((
            "Signup rate",
            html! { (pct(r.signup_rate)) span.muted.small { " at least" } },
        ));
    }
    facts.push((
        "Left",
        html! {
            @if r.judged > 0 { (compact(r.churned)) " of " (compact(r.judged)) span.muted.small { " here for long enough to tell" } }
            @else { span.muted { "Too early to tell" } }
        },
    ));
    if !r.names.is_empty() {
        facts.push((
            "Names",
            html! {
                @for (i, n) in r.names.iter().enumerate() { @if i > 0 { ", " } (n.name) " " (compact(n.people)) }
                @if r.others > 0 { ", others " (compact(r.others)) }
                span.muted.small { " (visitors too)" }
            },
        ));
    }
    list_line(&ListLine {
        id: None,
        cells: html! {
            (line_title(name(by, r), &behind(by, r)))
            span.acq-n { strong.num { (compact(r.users)) } span.sr-only { " people" } (thin_bar(share(r.users, most), Tone::Use)) }
            span.acq-ring { @if some { (ring(r.value_rate())) span.sr-only { " first success" } } @else { span.muted { "—" } } }
            span.acq-back { @if some { span.num { (pct(share(r.returned, r.users))) } span.sr-only { " came back" } } @else { span.muted { "—" } } }
        },
        facts,
        actions: html! {},
        open: false,
    })
}
