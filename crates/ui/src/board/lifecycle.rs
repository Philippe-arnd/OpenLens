//! The board's Lifecycle block (#708, D-111): the tiles of
//! [`crate::people::stages`], which People › Acquisition also shows as a
//! view of its own (#1358).

use crate::*;

/// The Lifecycle block, when the window has an account, a visitor or an
/// active existing user (#1006).
pub(super) fn lifecycle(b: &Board) -> Markup {
    let Some(l) = b.lifecycle.as_ref() else {
        return html! {};
    };
    let period = super::period(b, "in the last 30 days");
    html! {
        section.card.pad.stack aria-labelledby="life-h" {
            div.section-head {
                h2 id="life-h" { "Lifecycle" }
            }
            (crate::people::stages(l, &period, b.population.is_some()))
        }
    }
}

#[cfg(test)]
mod tests {
    use super::super::tests::{full, page};
    use super::*;
    use openlens_engine::lifecycle::{Lifecycle, LifecycleLine, Stage, VisitorRate};

    /// D-341: with anonymous users, the visitors are those of an average day
    /// and their rate is made from all of them. The block says both, since
    /// the numbers side by side do not give that rate.
    #[test]
    fn the_visitors_of_an_average_day_are_said_to_be_so() {
        let mut b = full();
        b.lifecycle = Some(Lifecycle {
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
        b.population = Some(openlens_engine::population::Population {
            people: Some(5),
            share_of_daily_users: None,
            note: "Based on them.".into(),
        });
        let html = page(&b);
        assert!(said.iter().all(|s| html.contains(s)), "{html}");
    }
}
