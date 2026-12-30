//! Standing orders on the Alert rules page (#1090, #1379, D-234): what a person
//! allowed OpenLens to do alone, each run with its Undo, and for an admin
//! of every project the form that switches one on. Plain forms, no script.

use openlens_engine::commands::orders::{
    Choice, MAX_ACTIVE, MAX_DAYS, MAX_RUNS, OrderView, Reaction, RunView, State,
};

use crate::*;

/// An alert rule an order can wait for.
#[derive(Debug, Clone, Default)]
pub struct OrderRule {
    /// Its key.
    pub key: String,
    /// Its fingerprint as shown to the person.
    pub seen: String,
    /// The rule in words.
    pub words: String,
}

/// The section.
#[derive(Debug, Clone, Default)]
pub struct OrdersView {
    /// The orders, newest first.
    pub orders: Vec<OrderView>,
    /// The active alert rules.
    pub rules: Vec<OrderRule>,
    /// What an order could switch off now.
    pub choices: Vec<Choice>,
    /// The reader may switch orders on and off.
    pub admin: bool,
    /// Why the orders could not be read.
    pub unavailable: Option<String>,
}

fn when(at: i64) -> String {
    chrono::DateTime::from_timestamp(at, 0)
        .map_or_else(String::new, |t| t.format("%Y-%m-%d %H:%M UTC").to_string())
}

fn run(o: &OrderView, r: &RunView, base: &str, admin: bool) -> Markup {
    html! {
        li {
            (when(r.at)) ": "
            @if r.done { "OpenLens " (o.reaction.done(&o.target)) } @else { "OpenLens could not " (o.reaction.words(&o.target)) }
            " (" (r.cause) ")."
            @if let Some(at) = r.undone_at { " Undone on " (when(at)) "." }
            @if admin && r.can_undo {
                form.inline method="post" action={ (base) "/runs/" (r.id) "/undo" } {
                    button.btn.sm type="submit" { "Undo" }
                }
            }
        }
    }
}

/// The line of Next actions, for a project with an order: where they are
/// now. `orders` is how many there are, or why nobody knows.
pub fn orders_line(p: &ProjectInfo<'_>, orders: Result<usize, &str>) -> Markup {
    let place = html! { a href={ "/p/" (url_enc(p.id)) "/rules#orders" } { "What OpenLens may do by itself" } };
    html! {
        @match orders {
            Ok(0) => {},
            Ok(_) => p.muted id="orders" { (place) " is at the end of Alert rules." },
            Err(why) => p.muted id="orders" { (place) " is at the end of Alert rules, but it cannot be read now: " (why) },
        }
    }
}

impl OrdersView {
    /// An order that still acts waits for the rule `key`: changing the rule
    /// stops it.
    pub(crate) fn uses(&self, key: &str) -> bool {
        self.orders
            .iter()
            .any(|o| o.rule == key && matches!(o.state, State::On | State::Blocked))
    }
}

/// *What OpenLens may do by itself*, on the Alert rules page; nothing for a
/// reader when the project has no order.
pub(crate) fn orders_section(p: &ProjectInfo<'_>, v: &OrdersView) -> Markup {
    let base = format!("/p/{}/orders", url_enc(p.id));
    if v.orders.is_empty() && !v.admin && v.unavailable.is_none() {
        return html! {};
    }
    let ready = !v.rules.is_empty() && !v.choices.is_empty();
    html! {
        section.card.wide id="orders" aria-labelledby="orders-h" {
            h2 #orders-h { "What OpenLens may do by itself" (crate::glossary::bubble("orders-i", "What OpenLens may do by itself", html! {
                "Only on your flags, your surveys and the mood check, when one of your rules fires. Each order has an end date and a number of runs, and each run can be undone."
            })) }
            @if let Some(why) = &v.unavailable { p { "The orders cannot be read now: " (why) } }
            @else if v.orders.is_empty() { p { "No order: OpenLens changes nothing by itself." } }
            @if !v.orders.is_empty() { ul.orders { @for o in &v.orders { (order(o, &base, v.admin)) } } }
            @if v.admin && ready { (form(&base, v)) }
            @else if v.admin && v.unavailable.is_none() {
                p.small.muted { "To let OpenLens act, the project needs an active alert rule, and a flag, a survey or the mood check that is on." }
            }
        }
    }
}

/// One order: how it stands, its sentence, what it did.
fn order(o: &OrderView, base: &str, admin: bool) -> Markup {
    html! {
        li id={ "order-" (o.id) } {
            div.o-what {
                p { (crate::rows::state(o.state.word(), crate::draw::Tone::Quiet)) " " (o.words) }
                @if let Some(why) = &o.why { p.small.muted { "Why it is " (o.state.word()) ": " (why) "." } }
                @if !o.note.is_empty() { p.small { "Note: " q { (o.note) } } }
                @if o.runs.is_empty() { p.small.muted { "It has not run." } }
                @else { ul.small { @for r in &o.runs { (run(o, r, base, admin)) } } }
            }
            @if admin && matches!(o.state, State::On | State::Blocked) {
                form method="post" action={ (base) "/" (url_enc(&o.id)) "/revoke" } {
                    button.btn.sm type="submit" { "Stop this order" }
                }
            }
        }
    }
}

fn form(base: &str, v: &OrdersView) -> Markup {
    crate::components::action_dialog(
        &crate::components::ActionDialog {
            id: "add-order",
            icon: "task",
            label: "Let OpenLens act on a rule",
            action: base,
            submit: "Switch it on",
            note: html! { "OpenLens will act without asking you again. The events of an app come in with its public key, so anyone who has it can send some that make the rule fire: choose only what may safely be switched off. At most " (MAX_ACTIVE) " orders at once." },
            open: false,
        },
        html! {
            div.form-grid {
                label.field { "When this alert rule fires"
                    select name="rule" required {
                        @for r in &v.rules { option value={ (r.key) ":" (r.seen) } { (r.words) } }
                    }
                    small { "If the rule changes later, the order stops acting until you switch on a new one." }
                }
                label.field { "Do this"
                    select name="act" required {
                        @for c in &v.choices {
                            option value={ (c.reaction.as_str()) ":" (c.target) } {
                                @match c.reaction {
                                    Reaction::FlagOff => { "Turn the flag " (c.target) " off" }
                                    Reaction::SurveyPause => { "Pause the survey " (c.target) }
                                    Reaction::MoodPause => { "Pause the mood check" }
                                }
                            }
                        }
                    }
                }
                label.field { "For how many days"
                    input type="number" name="days" min="1" max=(MAX_DAYS) value="30" required;
                }
                label.field { "At most how many times"
                    input type="number" name="max_runs" min="1" max=(MAX_RUNS) value="1" required;
                }
                label.field { "Why"
                    input type="text" name="note" maxlength="300";
                }
            }
        },
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    fn stopped() -> OrderView {
        OrderView {
            id: "ab12".into(),
            state: State::Stopped,
            words: "When <b>x</b> fires".into(),
            rule: "errors".into(),
            reaction: Reaction::FlagOff,
            target: "editor".into(),
            note: String::new(),
            created_at: 0,
            ends_at: 0,
            max_runs: 1,
            runs: vec![RunView {
                id: 7,
                at: 0,
                cause: "12%".into(),
                done: true,
                undone_at: None,
                can_undo: true,
            }],
            why: None,
        }
    }

    const P: ProjectInfo<'_> = ProjectInfo {
        id: "shop",
        name: "Shop",
        key: "k",
    };

    #[test]
    fn a_run_has_its_undo_for_an_admin_only() {
        let mut v = OrdersView {
            orders: vec![stopped()],
            admin: true,
            ..OrdersView::default()
        };
        let html = orders_section(&P, &v).into_string();
        assert!(html.contains("action=\"/p/shop/orders/runs/7/undo\""));
        assert!(!html.contains("<b>x</b>") && !html.contains("/revoke"));
        v.admin = false;
        let html = orders_section(&P, &v).into_string();
        assert!(html.contains("turned the flag") && !html.contains("<form"));
        v.orders.clear();
        assert!(orders_section(&P, &v).into_string().is_empty());
        // Orders nobody could read are not a project without one.
        v.unavailable = Some("the store is busy".into());
        assert!(
            orders_section(&P, &v)
                .into_string()
                .contains("the store is busy")
        );
    }

    /// Only an order that still acts holds its rule.
    #[test]
    fn a_rule_is_used_by_an_order_that_still_acts() {
        for (state, uses) in [
            (State::On, true),
            (State::Blocked, true),
            (State::Stopped, false),
            (State::UsedUp, false),
            (State::Ended, false),
        ] {
            let v = OrdersView {
                orders: vec![OrderView { state, ..stopped() }],
                ..OrdersView::default()
            };
            assert_eq!(v.uses("errors"), uses, "{state:?}");
            assert!(!v.uses("silence"));
        }
    }
}
