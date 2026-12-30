//! Objectives (#272): a few goals under one sentence, until a date.

use super::*;

/// The objectives that run.
pub(super) fn open(pid: &str, ev: &Evaluated, admin: bool) -> Markup {
    let page = format!("/p/{pid}/goals");
    let open: Vec<&ObjectiveRow> = ev
        .objectives
        .iter()
        .filter(|o| o.objective.archived.is_none())
        .collect();
    html! {
        @if ev.objectives_unread.is_some() {
            section.card.pad aria-labelledby="obj-h" {
                h2 id="obj-h" { "Objectives" }
                p.muted { "The objectives could not be read now. The goals do not depend on them." }
            }
        } @else if !open.is_empty() {
            section.card.pad.stack aria-labelledby="obj-h" {
                h2 id="obj-h" { "Objectives" }
                @for o in &open {
                    div.objective {
                        p {
                            strong { (o.objective.title) } " "
                            span class=(goal_tone(o.good, o.bad)) { (o.status) }
                            span.muted.small { " · until " (o.objective.end) }
                        }
                        ul.plain-list.small { @for r in &o.results {
                            li { (r.name) ": " strong { (r.current.map_or_else(|| "—".into(), |c| kpi_beside(c, r.target, r.share))) } " → " (kpi_limit(r.target, r.share)) " · " (r.status) }
                        } }
                        @if admin { a.btn.ghost href=(crate::detail::confirm_item_href(&page, Confirm::Remove, &o.objective.id)) { "Remove…" } }
                    }
                }
                p.muted.small { "An objective is missed when one of its key results is, reached when all are, and is archived with the final values when its period ends." }
            }
        }
    }
}

/// The form that sets one, from the goals that run.
pub(super) fn set(pid: &str, rows: &[GoalRow], deadline: &str) -> Markup {
    crate::components::action_dialog(
        &crate::components::ActionDialog {
            id: "set-objective",
            icon: "flag",
            label: "Set an objective",
            action: &format!("/p/{pid}/objectives"),
            submit: "Set the objective",
            note: html! { "It is reached when every key result is." },
            open: false,
        },
        html! {
            p.muted { "A few goals under one title, until a date." }
            div.form-grid {
                label.field { "Objective"
                    input type="text" name="title" required maxlength="140" placeholder="Make onboarding effortless";
                }
                @for (i, name) in ["goal1", "goal2", "goal3"].iter().enumerate() {
                    label.field { "Key result " (i + 1)
                        select name=(name) {
                            option value="" { (if i == 0 { "key result…" } else { "(optional)" }) }
                            @for r in rows { option value=(r.goal.id) { (r.name) " → " (kpi_limit(r.goal.target, r.share)) } }
                        }
                    }
                }
                label.field { "Until"
                    input type="date" name="end" value=(deadline) required;
                    small { "The end of the period (YYYY-MM-DD)." }
                }
            }
        },
    )
}

/// Those whose period is over, with their final values.
pub(super) fn past(ev: &Evaluated) -> Markup {
    let past: Vec<(&ObjectiveRow, &openlens_engine::goals::Archived)> = ev
        .objectives
        .iter()
        .filter_map(|o| Some((o, o.objective.archived.as_ref()?)))
        .collect();
    html! {
        @if !past.is_empty() {
            section.card.pad.stack aria-labelledby="past-h" {
                h2 id="past-h" { "Past objectives" }
                ul.plain-list.small { @for (o, a) in &past {
                    li {
                        strong { (o.objective.title) } " "
                        span class=(goal_tone(a.achieved, !a.achieved)) { (if a.achieved { "achieved" } else { "missed" }) }
                        span.muted { " · " (o.objective.start) " – " (o.objective.end) }
                        @for r in &a.results { br; (final_value(r)) }
                    }
                } }
            }
        }
    }
}

/// A key result as the archive keeps it: (goal id, label, value, target,
/// reached).
fn final_value((_, label, v, target, ok): &(String, String, Option<f64>, f64, bool)) -> Markup {
    let share = openlens_engine::goals::label_is_share(label);
    html! {
        (label) ": " (v.map_or_else(|| "—".into(), |x| kpi_beside(x, *target, share)))
        " (target " (kpi_limit(*target, share)) ") " (if *ok { "✓" } else { "✗" })
    }
}
