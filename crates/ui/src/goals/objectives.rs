//! Objectives (#272): a few goals under one sentence, until a date.

use super::list::Against;
use super::*;
use crate::rows::line_title;

/// How an admin starts again a document that cannot be read.
pub const UNREADABLE_HOW: &str = "https://github.com/Philippe-arnd/OpenLens/blob/main/docs/deploy/README.md#when-a-list-or-a-setting-cannot-be-read";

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
                p.muted {
                    "The objectives cannot be read. The goals do not depend on them. If it stays so, an admin of every project starts them again from an empty list. The old content is set aside. "
                    a href=(UNREADABLE_HOW) { "How to do it" }
                }
            }
        } @else if !open.is_empty() {
            section.card.pad.goal-list aria-labelledby="obj-h" {
                h2 id="obj-h" { "Objectives" }
                @for o in &open {
                    div.objective {
                        div.obj-head {
                            (line_title(&o.objective.title, &format!("Until {}", day_in_words(&o.objective.end))))
                            span class=(goal_tone(o.good, o.bad)) { (list::capital(&o.status)) }
                            @if admin { a.btn.ghost href=(crate::detail::confirm_item_href(&page, Confirm::Remove, &o.objective.id)) { "Remove…" span.sr-only { " " (o.objective.title) } } }
                        }
                        @for r in &o.results { (key_result(r, ev.unread.is_some())) }
                    }
                }
                p.muted.small { "An objective is missed when one of its key results is, reached when all are, and is archived with the final values when its period ends." }
            }
        }
    }
}

/// A key result, as the line of its goal. One whose time is over keeps the
/// value of its last day.
fn key_result(r: &KeyResult, unread: bool) -> Markup {
    let note = match &r.ended {
        Some(day) => format!("Ended on {}", day_in_words(day)),
        None => String::new(),
    };
    let against = Against {
        name: &r.name,
        current: r.current,
        behind: r.behind,
        standing: r.standing,
        target: r.target,
        up: r.up,
        share: r.share,
        unread,
    };
    html! { div.goal-kr { (line_title(&r.name, &note)) (against.cells()) } }
}

/// The form that sets one, from the goals that run: open when it was
/// `refused`, with what was typed.
pub(super) fn set(
    pid: &str,
    ev: &Evaluated,
    deadline: &str,
    refused: Option<&FormErrors>,
) -> Markup {
    let blank = FormErrors::new();
    let e = refused.unwrap_or(&blank);
    crate::components::action_dialog(
        &crate::components::ActionDialog {
            id: "set-objective",
            icon: "flag",
            label: "Set an objective",
            action: &format!("/p/{pid}/objectives"),
            submit: "Set the objective",
            note: html! { "It is reached when every key result is." },
            open: refused.is_some(),
        },
        html! {
            (e.summary())
            p.muted { "A few goals under one title, until a date." }
            div.form-grid {
                label.field { "Objective"
                    input #objective-title type="text" name="title" required maxlength="140" placeholder="Make onboarding effortless"
                        value=[e.value("objective-title", None)]
                        aria-invalid=[e.invalid("objective-title")] aria-describedby=[e.described_by("objective-title")];
                    (e.message("objective-title"))
                }
                @for (i, name) in ["goal1", "goal2", "goal3"].iter().enumerate() {
                    @let id = format!("objective-{name}");
                    @let picked = e.value(&id, None);
                    label.field { "Key result " (i + 1)
                        select id=(id) name=(name) aria-invalid=[e.invalid(&id)] aria-describedby=[e.described_by(&id)] {
                            option value="" { (if i == 0 { "key result…" } else { "(optional)" }) }
                            // A goal that was picked keeps its place when no goal can be read.
                            @if let (Some(id), true) = (picked.filter(|id| !id.is_empty()), ev.goals_unread.is_some()) {
                                option value=(id) selected { "The goal you picked" }
                            }
                            @for r in &ev.rows { option value=(r.goal.id) selected[picked == Some(r.goal.id.as_str())] { (r.name) " → " (kpi_limit(r.goal.target, r.share)) } }
                        }
                        (e.message(&id))
                    }
                }
                label.field { "Until"
                    input #objective-end type="date" name="end" value=[e.value("objective-end", Some(deadline))] required
                        aria-invalid=[e.invalid("objective-end")] aria-describedby=[e.described_by("objective-end")];
                    (e.message("objective-end"))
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
    let achieved = past.iter().filter(|(_, a)| a.achieved).count();
    html! {
        @if !past.is_empty() {
            details.card.pad.goal-list.goals-over {
                summary { h2 { "Past objectives" } span.muted.small { (past.len()) ", " (achieved) " achieved" } (icon("chev")) }
                @for (o, a) in &past {
                    div.objective {
                        div.obj-head {
                            (line_title(&o.objective.title, &format!("{} – {}", day_in_words(&o.objective.start), day_in_words(&o.objective.end))))
                            span class=(goal_tone(a.achieved, !a.achieved)) { (if a.achieved { "Achieved" } else { "Missed" }) }
                        }
                        ul.plain-list.small { @for r in &a.results { li { (final_value(r)) } } }
                    }
                }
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
