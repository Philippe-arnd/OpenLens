//! The Goals page (#235, #1337): one line per goal, then the measures
//! without a goal, the objectives and what is over.

use chrono::Datelike;

use super::*;
use crate::glossary::bubble;
use crate::page_head::{PageHead, page_head};

mod dialog;
mod list;
mod objectives;
pub use dialog::{GUARDS, GoalForm, goal_number};
pub use list::suggested as goal_suggested;
pub use objectives::UNREADABLE_HOW;

/// What the Goals page shows, as `goals.list` returns it (#494).
pub use openlens_engine::commands::goals::{
    Evaluated, GoalChoice, GoalRow, KeyResult, ObjectiveRow,
};

pub(crate) fn kpi_fmt(v: f64, share: bool) -> String {
    if share {
        pct(v)
    } else if v.abs() >= 100.0 {
        format!("{v:.0}")
    } else {
        // Nobody writes 40 people as 40.00.
        let two = format!("{v:.2}");
        two.trim_end_matches('0').trim_end_matches('.').to_owned()
    }
}

/// A day in words: "31 March", with its year when it is not this one.
pub(crate) fn day_in_words(day: &str) -> String {
    chrono::NaiveDate::parse_from_str(day, "%Y-%m-%d").map_or_else(
        |_| day.to_owned(),
        |d| {
            let this = d.year() == chrono::Utc::now().year();
            d.format(if this { "%-d %B" } else { "%-d %B %Y" })
                .to_string()
        },
    )
}

/// A limit somebody chose for the KPI (a target, a guardrail), as written.
pub(crate) fn kpi_limit(v: f64, share: bool) -> String {
    if share {
        openlens_engine::shares::limit(v)
    } else {
        kpi_fmt(v, false)
    }
}

/// The KPI's value beside its `limit`: a missed one never reads as met.
fn kpi_beside(v: f64, limit: f64, share: bool) -> String {
    if share {
        openlens_engine::shares::beside(v, limit)
    } else {
        kpi_fmt(v, false)
    }
}

/// How far a goal has come from its baseline towards its target (0–1),
/// once the KPI has a value now.
pub(crate) fn travelled(g: &openlens_engine::goals::Goal, current: Option<f64>) -> Option<f64> {
    current.map(|c| {
        let total = g.target - g.baseline;
        if total.abs() < 1e-12 {
            1.0
        } else {
            ((c - g.baseline) / total).clamp(0.0, 1.0)
        }
    })
}

/// A goal's progress bar (#550): the bar's width is an SVG attribute (the
/// CSP forbids `style`), never wider than its track.
pub(crate) fn goal_progress(frac: f64) -> Markup {
    let frac = if frac.is_finite() {
        frac.clamp(0.0, 1.0)
    } else {
        0.0
    };
    let w = if frac > 0.0 {
        (frac * 100.0).max(1.5)
    } else {
        0.0
    };
    html! {
        svg.progress role="img" aria-label={ (pct(frac)) " of the way to the target" } viewBox="0 0 100 6" preserveAspectRatio="none" {
            rect.track width="100" height="6" {}
            rect.bar width=(format!("{w:.1}")) height="6" {}
        }
    }
}

/// The classes of a status tag.
fn goal_tone(good: bool, bad: bool) -> &'static str {
    if good {
        "tag tone-good"
    } else if bad {
        "tag tone-bad"
    } else {
        "tag"
    }
}

/// The Goals page. `deadline` is the one a form starts with; `form` opens the
/// dialog that sets or changes a goal.
pub fn goals(
    p: &ProjectInfo<'_>,
    ev: &Evaluated,
    deadline: &str,
    form: Option<&GoalForm>,
    viewer: RowActions<'_>,
) -> Markup {
    let admin = viewer.admin();
    // The dialog of an objective that was refused is not the one of a goal.
    let refused = form.filter(|f| f.objective).map(|f| &f.errors);
    let form = form.filter(|f| !f.objective);
    let page = format!("/p/{}/goals", p.id);
    // `?confirm=remove&item=<id>`: the dialog removing that goal or
    // objective (#681); its POST checks the typed word.
    let removing = |id: &str| admin && Pending::asks(viewer.pending, Confirm::Remove, id);
    let n = ev.rows.len();
    // Every deadline is YYYY-MM-DD: the greatest is the last.
    let last = ev.rows.iter().map(|r| r.goal.deadline.as_str()).max();
    let unread = ev.goals_unread.is_some();
    let line = html! {
        @match last {
            Some(day) => { (n) " " (if n == 1 { "goal" } else { "goals" }) ", until " (day_in_words(day)) },
            None if unread => { "The goals could not be read now" },
            None => { "No goal yet" },
        }
    };
    let about = html! { "A goal is a number you want to reach, by a date. It gives a measure its colour: better, too close to call, or worse than the goal." };
    let offer = html! {
        @if admin && !ev.choices.is_empty() {
            a.btn.primary href={ (page) "?set" } data-set="" data-opener[form.is_some_and(|f| f.change.is_none())] { "Set a goal" }
        }
    };
    let free = list::without_a_goal(p.id, ev, admin);
    let changing = form.and_then(|f| f.change.as_deref());
    layout(
        "Goals",
        Some(p),
        html! {
            // Outside of the rest: the shell puts the tabs under it.
            (page_head(&PageHead { title: "Goals", about: Some(about), line, actions: offer }))
            div.goals-page {
                @if admin { (dialog::dialog(p.id, ev, deadline, form)) }
                @if unread {
                    section.card.pad aria-labelledby="unread-h" {
                        h2 id="unread-h" { "Goals" }
                        p.muted {
                            "The goals cannot be read. If it stays so, an admin of every project starts them again from an empty list. The old content is set aside. "
                            a href=(UNREADABLE_HOW) { "How to do it" }
                        }
                    }
                } @else if n == 0 {
                    (free)
                } @else {
                    (list::your_goals(p.id, ev, admin, changing))
                    (free)
                }
                (objectives::open(p.id, ev, admin))
                // Where the board's "Set goal" lands for someone who cannot.
                @if !admin { p.muted.small #set-goal-h { "Only an admin can set a goal." } }
                @if admin && (n > 0 || refused.is_some()) { (objectives::set(p.id, ev, deadline, refused)) }
                (list::past_goals(p.id, ev, admin))
                (objectives::past(ev))
            }
            @for r in ev.rows.iter().chain(&ev.past).filter(|r| removing(r.goal.id.as_str())) {
                (crate::detail::word_dialog(&format!("Remove the goal on {}?", r.name),
                    html! { "It is no longer tracked. The measure itself stays." },
                    &format!("/p/{}/goals/{}/delete", p.id, crate::url_enc(&r.goal.id)), Confirm::Remove, "Remove", &page))
            }
            @for o in ev.objectives.iter().filter(|o| removing(o.objective.id.as_str())) {
                (crate::detail::word_dialog(&format!("Remove the objective {}?", o.objective.title),
                    html! { "It is no longer tracked. Its goals stay." },
                    &format!("/p/{}/objectives/{}/delete", p.id, crate::url_enc(&o.objective.id)), Confirm::Remove, "Remove", &page))
            }
        },
    )
}

#[cfg(test)]
#[path = "goals/dialog_tests.rs"]
mod dialog_tests;
#[cfg(test)]
mod tests;
