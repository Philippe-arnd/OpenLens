//! The board's Lifecycle block (#708, D-111): visitor → account created →
//! activated → paid → retained, one tile per stage the engine returned
//! (a stage without data is not there: an internal tool shows no visitor
//! and no paid tile). The numbers are those of the `lifecycle` command.
//! Under the tiles, the existing users (signed up before the window) and
//! why the cohort is empty, when it is (#1006, D-159).

use super::{Kpi, kpi_tile};
use crate::*;
use openlens_engine::lifecycle::{Lifecycle, LifecycleLine};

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

/// The Lifecycle block, when the window has an account, a visitor or an
/// active existing user (#1006).
pub(super) fn lifecycle(w: &openlens_engine::WithAside) -> Markup {
    let b = &w.home;
    let Some(l): Option<&Lifecycle> = w.aside.lifecycle.as_ref() else {
        return html! {};
    };
    let period = super::period(b, "in the last 30 days");
    let line = &l.total;
    let average = b.population.is_some();
    let rated = line.visitor_rate.as_ref().is_some_and(|r| r.available);
    html! {
        section.card.pad.stack aria-labelledby="life-h" {
            div.section-head {
                h2 id="life-h" { "Lifecycle" }
            }
            div.kpis {
                @for s in &line.stages {
                    (kpi_tile(None, label(s.key), Kpi {
                        value: html! { (compact(s.people)) },
                        sub: sub(line, s.key, &period, average),
                        moved: None,
                        more: (s.key == "account").then(|| visitor_rate(line)).flatten(),
                    }))
                }
            }
            @if let Some(e) = existing(line, &period) {
                p.small { (e) }
            }
            @if let Some(n) = &l.note {
                p.small { (n) }
            }
            p.muted.small {
                "A stage shows only when the data has it. Signup: the account's "
                code { "created_at" } " when the app sends it, else the first identify. The visitor → account rate is a lower bound: a signup on another device leaves no link."
                @if average && rated {
                    " It is made from every visitor of the period, not from those of an average day."
                }
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::super::tests::full;
    use super::*;
    use openlens_engine::lifecycle::{Stage, VisitorRate};

    /// D-341: with anonymous users, the visitors are those of an average day
    /// and their rate is made from all of them. The block says both, since
    /// the numbers side by side do not give that rate.
    #[test]
    fn the_visitors_of_an_average_day_are_said_to_be_so() {
        let mut b = openlens_engine::WithAside::of(full(), openlens_engine::Aside::default());
        b.aside.lifecycle = Some(Lifecycle {
            days: 30,
            churn_days: 14,
            total: LifecycleLine {
                value: String::new(),
                stages: vec![
                    Stage {
                        key: "visitor",
                        people: 8,
                    },
                    Stage {
                        key: "account",
                        people: 5,
                    },
                ],
                visitor_rate: Some(VisitorRate {
                    available: true,
                    why: None,
                    visitors: 235,
                    linked_accounts: 5,
                    accounts: 5,
                    rate: 5.0 / 240.0,
                    upper: 5.0 / 240.0,
                }),
                retention: None,
                existing: None,
            },
            by: None,
            groups: Vec::new(),
            note: None,
        });
        let said = ["anonymous, a day on average", "every visitor of the period"];
        let html = lifecycle(&b).into_string();
        assert!(said.iter().all(|s| !html.contains(s)), "{html}");
        b.home.population = Some(openlens_engine::population::Population {
            people: Some(5),
            share_of_daily_users: None,
            note: "Based on them.".into(),
        });
        let html = lifecycle(&b).into_string();
        assert!(said.iter().all(|s| html.contains(s)), "{html}");
    }
}
