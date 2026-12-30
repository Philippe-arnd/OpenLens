//! Every step of the lifecycle (#708, #1358, D-111), a view of People ›
//! Acquisition: visitor → account created → invited → activated → paid →
//! retained, one tile per stage the engine returned (a stage without data is
//! not there: an internal tool shows no visitor and no paid tile), then the
//! same split by channel, role, plan or release. The numbers are those of
//! the `lifecycle` command. The stages are not joined: with anonymous users
//! the visitors are those of an average day, not the people who then made an
//! account (D-341).

use openlens_engine::lifecycle::{Lifecycle, LifecycleLine};

use crate::board::{Kpi, kpi_tile};
use crate::explore::filtered_href;
use crate::rows::{Choice, pills};
use crate::*;

/// What the steps can be split by: (query value, label).
const SPLITS: [(&str, &str); 5] = [
    ("", "Everyone"),
    ("channel", "Channel"),
    ("role", "Role"),
    ("plan", "Plan"),
    ("release", "Release"),
];

/// A stage's tile label.
fn label(key: &str) -> &'static str {
    match key {
        "visitor" => "Visitors",
        "account" => "Accounts created",
        "invited" => "Invited",
        "activated" => "Activated",
        "paid" => "Paid",
        _ => "Retained",
    }
}

/// The visitor → account rate, in words: a lower bound with its upper
/// one, or why it is not available (rule 11).
fn visitor_rate(l: &LifecycleLine) -> Option<String> {
    let r = l.visitor_rate.as_ref()?;
    Some(if r.available {
        format!(
            "Visitor → account: at least {} (at most {})",
            pct(r.rate),
            pct(r.upper)
        )
    } else {
        format!(
            "Visitor → account: {}",
            r.why.as_deref().unwrap_or("not available")
        )
    })
}

/// One stage's line under its number. `average`: the visitors are those of
/// an average day (D-341).
fn sub(l: &LifecycleLine, key: &str, period: &str, average: bool) -> String {
    let accounts = l
        .stages
        .iter()
        .find(|s| s.key == "account")
        .map_or(0, |s| s.people);
    let of = |n: i64| pct(n as f64 / accounts.max(1) as f64);
    let people = l
        .stages
        .iter()
        .find(|s| s.key == key)
        .map_or(0, |s| s.people);
    match key {
        "visitor" if average => format!("anonymous, a day on average, {period}"),
        "visitor" => format!("anonymous, {period}"),
        "account" => format!("signed up {period}"),
        "invited" => format!("{} of them accepted an invitation", of(people)),
        "activated" => format!("{} of them reached a success event", of(people)),
        "paid" => format!("{} of them paid on a success event", of(people)),
        _ => match &l.retention {
            Some(r) if r.judged > 0 => format!(
                "of {} old enough to judge, active in the last 7 days; {} churned",
                compact(r.judged),
                compact(r.churned)
            ),
            _ => "none old enough to judge yet (older than the churn window)".to_owned(),
        },
    }
}

/// The existing base in words (#1006, D-159): the people who signed up
/// before the period and were active in it, outside the cohort above.
fn existing(l: &LifecycleLine, period: &str) -> Option<String> {
    let e = l.existing.as_ref()?;
    Some(format!(
        "Existing users (signed up before): {} active {period}, {} in the last 7 days, {} churned",
        compact(e.active),
        compact(e.retained_7d),
        compact(e.churned)
    ))
}

/// The stages of everyone in tiles, the existing users, and why the cohort is
/// empty, when it is (#1006, D-159). `average`: the visitors are those of an
/// average day.
fn stages(l: &Lifecycle, period: &str, average: bool) -> Markup {
    let line = &l.total;
    html! {
        div.kpis {
            @for s in &line.stages {
                (kpi_tile(None, label(s.key), Kpi {
                    value: html! { (compact(s.people)) },
                    sub: sub(line, s.key, period, average),
                    moved: None,
                    more: (s.key == "account").then(|| visitor_rate(line)).flatten(),
                }))
            }
        }
        @if let Some(e) = existing(line, period) {
            p.small { (e) }
        }
        @if let Some(n) = &l.note {
            p.small { (n) }
        }
    }
}

/// What the stages are, behind the ⓘ of their card.
fn explained(l: &Lifecycle, average: bool) -> Markup {
    let rate = l.total.visitor_rate.as_ref();
    html! {
        "A stage shows only when the data has it. Signup: the account's "
        code { "created_at" } " when the app sends it, else the first identify. The visitor → account rate is a lower bound: a signup on another device leaves no link."
        @if average && rate.is_some_and(|r| r.available) {
            " It is made from every visitor of the period, not from those of an average day."
        }
    }
}

/// The address of this view, split `by`, filters kept.
pub(super) fn link(pid: &str, f: &Filters, by: &str) -> String {
    let mut page = vec![("view", "lifecycle")];
    if !by.is_empty() {
        page.push(("by", by));
    }
    filtered_href(pid, "/acquisition", f, &page)
}

/// Every step, for everyone, then for each group of the split. `average`:
/// some users are anonymous, so the visitors are those of an average day.
/// `home`: the board of Home, for where the visitors came from (#1317).
pub fn lifecycle(
    p: &ProjectInfo<'_>,
    b: &Board,
    f: &Filters,
    l: &Lifecycle,
    average: bool,
    home: &FromHome<openlens_engine::WithAside>,
) -> Markup {
    let by = l.by.unwrap_or("");
    let hrefs = SPLITS.map(|(key, _)| link(p.id, f, key));
    let splits: Vec<Choice<'_>> = SPLITS
        .iter()
        .zip(&hrefs)
        .map(|((key, label), href)| Choice {
            label,
            count: None,
            href,
            on: *key == by,
        })
        .collect();
    let path = if by.is_empty() {
        "/acquisition?view=lifecycle".to_owned()
    } else {
        format!("/acquisition?view=lifecycle&by={by}")
    };
    layout_in(
        "Acquisition",
        Some(p),
        context_bar(p.id, b, f, &path, false),
        html! {
            (page_head(&PageHead {
                title: "Every step",
                about: Some(html! { "The lifecycle: from a visit to an account, a first success, a payment, and who is still here. People who signed up in the last " (l.days) " whole days; those who signed up before are counted apart." }),
                line: html! { a href=(filtered_href(p.id, "/acquisition", f, &[])) { "Back to Acquisition" } },
                actions: html! {},
            }))
            div.board.people {
                section.card.pad.stack aria-labelledby="life-h" {
                    (super::titled("life-h", "Lifecycle", explained(l, average), html! {}))
                    @if l.is_empty() {
                        p.muted { "Nobody in these " (l.days) " days yet: no visitor, no account created and no active user." }
                    } @else {
                        (stages(l, &format!("in the last {} days", l.days), average))
                    }
                }
                section.card aria-labelledby="life-split" {
                    h2 id="life-split" { "Split by" }
                    div.list-tools { (pills("Split by", &splits)) }
                    @if by.is_empty() {
                        p.muted.small { "Choose a split to compare the steps of each group." }
                    } @else if l.groups.is_empty() {
                        p.muted { "No group in this period." }
                    } @else {
                        (groups(l, by))
                    }
                }
                (crate::board::moved::visitors(home))
            }
        },
    )
}

/// One line per group, a column per stage that somebody reached.
fn groups(l: &Lifecycle, by: &str) -> Markup {
    let keys: Vec<&str> = l.total.stages.iter().map(|s| s.key).collect();
    let name = SPLITS.iter().find(|s| s.0 == by).map_or("Group", |s| s.1);
    let of = |g: &LifecycleLine, key: &str| {
        g.stages
            .iter()
            .find(|s| s.key == key)
            .map_or(0, |s| s.people)
    };
    let existing = l.groups.iter().any(|g| g.existing.is_some());
    html! {
        div.scroll { table.plain {
            thead { tr {
                th scope="col" { (name) }
                @for key in &keys { (th_num(label(key))) }
                @if existing { (th_num("Signed up before, active")) }
            } }
            tbody { @for g in &l.groups {
                tr {
                    th scope="row" { @if g.value.is_empty() { span.muted { "Not known" } } @else { (g.value) } }
                    @for key in &keys { td.num { (compact(of(g, key))) } }
                    @if existing { td.num { (compact(g.existing.as_ref().map_or(0, |e| e.active))) } }
                }
            } }
        } }
        @if l.groups.len() >= 50 { p.muted.small { "The 50 largest groups." } }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use openlens_engine::lifecycle::{Stage, VisitorRate};

    fn line(value: &str, stages: &[(&'static str, i64)]) -> LifecycleLine {
        LifecycleLine {
            value: value.into(),
            stages: stages
                .iter()
                .map(|(key, people)| Stage {
                    key,
                    people: *people,
                })
                .collect(),
            visitor_rate: None,
            retention: None,
            existing: None,
        }
    }

    fn page(l: &Lifecycle) -> String {
        let p = ProjectInfo {
            id: "d",
            name: "D",
            key: "k",
        };
        let f = Filters {
            role: Some("admin".into()),
            ..Filters::default()
        };
        lifecycle(&p, &Board::default(), &f, l, false, &FromHome::BeingCounted).into_string()
    }

    /// An internal tool has no visitor and no payment: neither a tile nor a
    /// column says zero.
    #[test]
    fn a_stage_without_data_is_absent() {
        let l = Lifecycle {
            days: 90,
            churn_days: 14,
            total: line("", &[("account", 5), ("activated", 3), ("retained", 2)]),
            by: Some("channel"),
            groups: vec![
                line("search", &[("account", 4)]),
                line("", &[("account", 1)]),
            ],
            note: None,
        };
        let html = page(&l);
        let at = html.find("id=\"life-h\"").unwrap();
        let body = &html[at..];
        assert!(body.contains("Accounts created") && body.contains("Activated"));
        assert!(
            !body.contains(">Visitors<") && !body.contains(">Paid<"),
            "{body}"
        );
        assert!(
            body.contains(">search<") && body.contains("Not known"),
            "{body}"
        );
        assert!(!html.contains(" style="));
    }

    /// D-341: with anonymous users, the visitors are those of an average day
    /// and their rate is made from all of them. The page says both, since
    /// the numbers side by side do not give that rate.
    #[test]
    fn the_visitors_of_an_average_day_are_said_to_be_so() {
        let l = Lifecycle {
            days: 90,
            churn_days: 14,
            total: LifecycleLine {
                visitor_rate: Some(VisitorRate {
                    available: true,
                    why: None,
                    visitors: 235,
                    linked_accounts: 5,
                    accounts: 5,
                    rate: 5.0 / 240.0,
                    upper: 5.0 / 240.0,
                }),
                ..line("", &[("visitor", 8), ("account", 5)])
            },
            by: None,
            groups: Vec::new(),
            note: None,
        };
        let said = ["anonymous, a day on average", "every visitor of the period"];
        let of = |average| {
            let said = explained(&l, average).into_string();
            said + &stages(&l, "in the last 90 days", average).into_string()
        };
        let html = of(false);
        assert!(said.iter().all(|s| !html.contains(s)), "{html}");
        let html = of(true);
        assert!(said.iter().all(|s| html.contains(s)), "{html}");
    }

    #[test]
    fn the_split_in_use_is_marked_and_keeps_the_filters() {
        let l = Lifecycle {
            days: 90,
            churn_days: 14,
            total: line("", &[("account", 5)]),
            by: Some("plan"),
            groups: Vec::new(),
            note: None,
        };
        let html = page(&l);
        let at = html.find("aria-label=\"Split by\"").unwrap();
        let nav = &html[at..at + html[at..].find("</nav>").unwrap()];
        assert_eq!(nav.matches("aria-current=\"true\"").count(), 1, "{nav}");
        assert!(
            nav.contains("by=plan") && nav.contains("role=admin"),
            "{nav}"
        );
        assert_eq!(nav.matches("view=lifecycle").count(), 5, "{nav}");
        let empty = Lifecycle {
            total: line("", &[]),
            by: None,
            ..l
        };
        let html = page(&empty);
        assert!(html.contains("Nobody in these 90 days yet"), "{html}");
    }
}
