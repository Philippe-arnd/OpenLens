//! Standing orders on the Next actions page (#1090, D-234): what a person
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

fn tone(s: State) -> &'static str {
    match s {
        State::On => "good",
        State::Blocked => "warn",
        State::UsedUp | State::Ended | State::Stopped => "muted",
    }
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

/// The section of the Next actions page; nothing for a reader when the
/// project has no order.
pub fn orders_section(p: &ProjectInfo<'_>, v: &OrdersView) -> Markup {
    let base = format!("/p/{}/orders", url_enc(p.id));
    if let Some(why) = &v.unavailable {
        return html! { p.muted.small { "The standing orders could not be read: " (why) } };
    }
    if v.orders.is_empty() && !v.admin {
        return html! {};
    }
    html! {
        section.card.wide id="orders" aria-labelledby="orders-h" {
            h2 #orders-h { (icon("task")) "Standing orders" }
            p.small.muted { "What OpenLens may switch off by itself when one of your alert rules fires. It touches your flags, your surveys and the mood check, nothing outside OpenLens. Each order has an end date and a number of runs, and each run can be undone." }
            @if v.orders.is_empty() { p { "None: OpenLens changes nothing by itself." } }
            @for o in &v.orders {
                div id={ "order-" (o.id) } {
                    p { span class={ "tag tone-" (tone(o.state)) } { (o.state.word()) } " " (o.words) }
                    @if let Some(why) = &o.why { p.small.muted { "Why it is " (o.state.word()) ": " (why) "." } }
                    @if !o.note.is_empty() { p.small { "Note: " q { (o.note) } } }
                    @if !o.runs.is_empty() { ul.small { @for r in &o.runs { (run(o, r, &base, v.admin)) } } }
                    @if v.admin && matches!(o.state, State::On | State::Blocked) {
                        form.inline method="post" action={ (base) "/" (url_enc(&o.id)) "/revoke" } {
                            button.btn.sm type="submit" { "Stop this order" }
                        }
                    }
                }
            }
            @if v.admin && (v.rules.is_empty() || v.choices.is_empty()) {
                p.small.muted { "To switch one on, the project needs an active alert rule, and a flag, a survey or the mood check that is on." }
            }
        }
        @if v.admin && !v.rules.is_empty() && !v.choices.is_empty() {
            (form(&base, v))
        }
    }
}

fn form(base: &str, v: &OrdersView) -> Markup {
    crate::components::action_dialog(
        &crate::components::ActionDialog {
            id: "add-order",
            icon: "task",
            label: "Switch on a standing order",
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

    fn order() -> OrderView {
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
            orders: vec![order()],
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
    }
}
