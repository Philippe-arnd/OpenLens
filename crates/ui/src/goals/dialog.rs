//! The dialog that sets or changes a goal (#1338): a measure, a target, a
//! date, and how the value stands today against that target.
//!
//! It works without a script: a link to `?set=<kpi>` or `?change=<goal>`
//! renders it open, and the form posts. `goal.js` opens it in place, moves
//! the target by a step, follows the measure and says the reading at once,
//! from the `data-` attributes written here, with the rule of
//! `openlens_engine::goals::standing`.

use openlens_engine::commands::goals::Best;
use openlens_engine::goals::{Spread, Standing};

use super::list::suggested;
use super::*;
use crate::components::{ActionDialog, dialog_box};
use crate::draw::Tone;
use crate::rows::state;

/// Guardrails a goal has at most.
pub const GUARDS: usize = 3;

/// The dialog, when the page opens with it.
#[derive(Debug, Clone, Default)]
pub struct GoalForm {
    /// The goal to change; none for a new one.
    pub change: Option<String>,
    /// The measure asked for.
    pub kpi: Option<String>,
    /// It is the form of an objective, not of a goal.
    pub objective: bool,
    /// What was refused, and what was typed.
    pub errors: FormErrors,
}

/// What the dialog knows of a measure.
struct Measure<'a> {
    kpi: &'a str,
    name: &'a str,
    up: bool,
    share: bool,
    current: Option<f64>,
    spread: Spread,
    best: Option<&'a Best>,
    /// The target to start with.
    offered: f64,
    /// Its value could not be read.
    unread: bool,
}

impl<'a> Measure<'a> {
    fn of(c: &'a GoalChoice) -> Self {
        Self {
            kpi: &c.kpi,
            name: &c.name,
            up: c.up,
            share: c.share,
            current: Some(c.current),
            spread: c.behind.spread,
            best: c.best.as_ref(),
            offered: suggested(c),
            unread: false,
        }
    }

    /// The measure of a goal, with its own target.
    fn of_goal(r: &'a GoalRow, ev: &'a Evaluated) -> Self {
        let choice = ev.choices.iter().find(|c| c.kpi == r.goal.kpi);
        Self {
            kpi: &r.goal.kpi,
            name: &r.name,
            up: r.goal.up,
            share: r.share,
            current: r.current,
            spread: r.behind.spread,
            best: choice.and_then(|c| c.best.as_ref()),
            offered: r.goal.target,
            unread: ev.unread.is_some(),
        }
    }

    /// The measure `kpi` that somebody picked, called `name`, when no measure
    /// or no goal can be read: what they typed is not lost.
    fn typed(kpi: &'a str, (name, up, share): &'a (String, bool, bool)) -> Self {
        Self {
            kpi,
            name: name.as_str(),
            up: *up,
            share: *share,
            current: None,
            spread: Spread::default(),
            best: None,
            offered: 0.0,
            unread: true,
        }
    }

    /// The value now, and the best one so far.
    fn said(&self) -> String {
        let show = |v| kpi_fmt(v, self.share);
        let Some(now) = self.current else {
            if self.unread {
                return format!("{} could not be read now.", self.name);
            }
            return format!("{} has no value now.", self.name);
        };
        let now = format!("{}: {} now.", self.name, show(now));
        match self.best {
            None => now,
            Some(b) => match &b.release {
                Some(r) => format!("{now} Its best release was {r}, with {}.", show(b.value)),
                None => format!(
                    "{now} Its best so far: {}, on {}.",
                    show(b.value),
                    day_in_words(&b.day)
                ),
            },
        }
    }

    /// The step of − and +, as the target is typed: a point of a share, or
    /// a tenth of one below 5%; the first figure below the size of a number.
    fn step(&self) -> f64 {
        if self.share {
            return if self.offered < 0.05 { 0.1 } else { 1.0 };
        }
        let size = 10f64.powf((self.offered.abs().max(0.001).log10() - 1.0).floor());
        if self.spread == Spread::Exact {
            size.max(1.0)
        } else {
            size
        }
    }

    fn side(&self) -> &'static str {
        if self.up { "At least" } else { "At most" }
    }
}

/// A number in the units a person types: a share in percent.
#[must_use]
pub fn goal_number(v: f64, share: bool) -> String {
    let v = if share { v * 100.0 } else { v };
    let three = format!("{v:.3}");
    three.trim_end_matches('0').trim_end_matches('.').to_owned()
}

/// The dialog of the page: closed, or open with what `form` asks for.
/// Nothing without a measure to set a goal on.
pub(super) fn dialog(pid: &str, ev: &Evaluated, deadline: &str, form: Option<&GoalForm>) -> Markup {
    let row = form
        .and_then(|f| f.change.as_ref())
        .and_then(|id| ev.rows.iter().find(|r| r.goal.id == *id));
    let blank = GoalForm::default();
    let f = form.unwrap_or(&blank);
    let asked = f.errors.value("goal-kpi", f.kpi.as_deref());
    let free = |c: &&GoalChoice| ev.rows.iter().all(|r| r.goal.kpi != c.kpi);
    let choice = ev
        .choices
        .iter()
        .find(|c| Some(c.kpi.as_str()) == asked)
        .or_else(|| ev.choices.iter().find(free))
        .or(ev.choices.first());
    // The goal to change, when no goal can be read: only its form is known.
    let lost = f
        .change
        .as_deref()
        .filter(|_| ev.goals_unread.is_some() && !f.errors.is_empty());
    let picked = asked
        .or(lost.map(|_| ""))
        .filter(|kpi| (!kpi.is_empty() || lost.is_some()) && !f.errors.is_empty());
    let mut info = openlens_engine::goals::kpi_info(picked.unwrap_or_default());
    if info.0.is_empty() {
        "The measure of this goal".clone_into(&mut info.0);
    }
    let measure = match (row, choice, picked) {
        (Some(r), ..) => Measure::of_goal(r, ev),
        (None, Some(c), _) => Measure::of(c),
        (None, None, Some(kpi)) => Measure::typed(kpi, &info),
        (None, None, None) => return html! {},
    };
    let changed = row.map(|r| r.goal.id.as_str()).or(lost);
    let (label, action, submit) = match changed {
        Some(id) => (
            if measure.kpi.is_empty() {
                "Change the goal".to_owned()
            } else {
                format!("Change the goal on {}", measure.name)
            },
            format!("/p/{pid}/goals/{}/change", crate::url_enc(id)),
            "Save the goal",
        ),
        None => (
            "Set a goal".to_owned(),
            format!("/p/{pid}/goals"),
            "Set the goal",
        ),
    };
    let fields = html! {
        (f.errors.summary())
        (fields(ev, &measure, (row, changed.is_some()), deadline, &f.errors))
    };
    dialog_box(
        &ActionDialog {
            id: "set-goal",
            icon: "flag",
            label: &label,
            action: &action,
            submit,
            note: html! {},
            open: form.is_some() && (changed.is_some() || f.change.is_none()),
        },
        fields,
        html! {},
    )
}

/// A measure to pick, with what `goal.js` reads of it.
fn option(m: &Measure<'_>, picked: bool) -> Markup {
    let range = m.spread.range();
    html! {
        option value=(m.kpi) selected[picked] data-up[m.up] data-share[m.share] data-exact[m.spread == Spread::Exact]
            data-now=[m.current] data-low=[range.map(|r| r.low)] data-high=[range.map(|r| r.high)]
            data-step=(m.step()) data-offered=(goal_number(m.offered, m.share)) data-said=(m.said()) { (m.name) }
    }
}

/// How the value stands today against the target typed: `goal.js` shows one
/// of these, and places the marks of the line. Without it nothing shows:
/// the line of the goal says so once it is set.
fn readings() -> Markup {
    let part = |of: &str, said: Markup| html! { span data-reading=(of) hidden { (said) } };
    html! {
        div.goal-today hidden {
            div data-line {
                svg.rline width="100%" height="34" aria-hidden="true" focusable="false" {
                    rect.track x="0" y="11" width="100%" height="12" rx="6" {}
                    rect.wanted y="11" height="12" rx="6" {}
                    line.range y1="17" y2="17" {}
                    circle.value cy="17" r="6.5" {}
                    line.goal y1="3" y2="31" {}
                }
            }
            p role="status" {
                (part(Standing::Better.key(), state("Today: better than the goal", Tone::Better)))
                (part(Standing::Close.key(), state("Today: too close to call", Tone::Close)))
                (part(Standing::Worse.key(), state("Today: worse than the goal", Tone::Worse)))
                (part(Standing::None.key(), html! { span.muted { "Today: no range for this measure, so nothing is said of it" } }))
            }
        }
    }
}

/// The fields, for a new goal or for one that `changes`: `row`, or none when
/// it could not be read.
fn fields(
    ev: &Evaluated,
    m: &Measure<'_>,
    (row, changes): (Option<&GoalRow>, bool),
    deadline: &str,
    e: &FormErrors,
) -> Markup {
    let offered = goal_number(m.offered, m.share);
    let by = row.map_or(deadline, |r| r.goal.deadline.as_str());
    let target = e.value("goal-target", Some(&offered));
    html! {
        label.field { "Measure"
            select #goal-kpi name="kpi" disabled[changes] aria-invalid=[e.invalid("goal-kpi")] aria-describedby=[e.described_by("goal-kpi")] {
                @if changes || ev.choices.is_empty() { (option(m, true)) } @else {
                    @for c in &ev.choices { (option(&Measure::of(c), c.kpi == m.kpi)) }
                }
            }
            (e.message("goal-kpi"))
        }
        // What the target was filled with: without a script, a target left
        // as it was after another measure is picked is that one's own.
        @if !changes { input type="hidden" name="offered" value={ (m.kpi) " " (offered) }; }
        // A list that is disabled is not sent. The measure of a goal does not
        // change: this one only names it if the goals cannot be read by then.
        @if changes { input type="hidden" name="kpi" value=(m.kpi); }
        div.goal-two {
            div.field {
                label for="goal-target" {
                    span data-side { @if changes && !m.kpi.is_empty() { (m.side()) } @else { "Target" } }
                    span data-unit hidden[!m.share] { " (%)" }
                }
                span.goal-step {
                    button.btn type="button" data-step-by="-1" aria-label="Lower" hidden { (icon("minus")) }
                    input #goal-target type="text" inputmode="decimal" name="target" autocomplete="off" value=[target]
                        aria-invalid=[e.invalid("goal-target")] aria-describedby=[e.described_by("goal-target")];
                    button.btn type="button" data-step-by="1" aria-label="Higher" hidden { (icon("plus")) }
                }
                (e.message("goal-target"))
            }
            label.field { "By"
                input #goal-by type="date" name="deadline" value=[e.value("goal-by", Some(by))]
                    aria-invalid=[e.invalid("goal-by")] aria-describedby=[e.described_by("goal-by")];
                (e.message("goal-by"))
            }
        }
        p.small.muted data-said-here { (m.said()) }
        (readings())
        (more(ev, m, row, e))
    }
}

/// The guardrails, the owner and a deadline counted in releases, closed
/// unless one of them is set or was refused.
fn more(ev: &Evaluated, m: &Measure<'_>, row: Option<&GoalRow>, e: &FormErrors) -> Markup {
    let goal = row.map(|r| &r.goal);
    let releases = goal.and_then(|g| g.releases).map(|n| n.to_string());
    let owner = goal.map(|g| g.owner.as_str());
    let set = goal.is_some_and(|g| !g.guardrails.is_empty() || !g.owner.is_empty());
    html! {
        details.goal-more open[set || releases.is_some() || !e.is_empty()] {
            summary { "More options" (icon("chev")) }
            fieldset {
                legend { "Must not get worse meanwhile" }
                @for i in 1..=GUARDS {
                    @let kept = goal.and_then(|g| g.guardrails.get(i - 1));
                    (guard(ev, m.kpi, i, kept, e))
                }
                small.muted { "Without a limit, it is 5% worse than now. Past it, you get an alert. A share is in percent." }
            }
            label.field { "Owner"
                input #goal-owner type="text" name="owner" maxlength="80" value=[e.value("goal-owner", owner)];
            }
            label.field { "Or a number of releases, in place of the date"
                input #goal-releases type="text" inputmode="numeric" name="releases" autocomplete="off" value=[e.value("goal-releases", releases.as_deref())]
                    aria-invalid=[e.invalid("goal-releases")] aria-describedby=[e.described_by("goal-releases")];
                (e.message("goal-releases"))
                small { "From today, with the median time between the releases so far." }
            }
        }
    }
}

/// One guardrail: a measure, and its limit.
fn guard(
    ev: &Evaluated,
    kpi: &str,
    i: usize,
    kept: Option<&openlens_engine::goals::Guardrail>,
    e: &FormErrors,
) -> Markup {
    let (id, limit) = (format!("goal-guard{i}"), format!("goal-limit{i}"));
    let share = |k: &str| openlens_engine::goals::kpi_info(k).2;
    let stored = kept.map(|g| goal_number(g.limit, share(&g.kpi)));
    let picked = e.value(&id, kept.map(|g| g.kpi.as_str())).unwrap_or("");
    // One that has no value now is still the one that was set.
    let gone = kept.filter(|g| ev.choices.iter().all(|c| c.kpi != g.kpi));
    let known = |k: &str| {
        k.is_empty() || gone.is_some_and(|g| g.kpi == k) || ev.choices.iter().any(|c| c.kpi == k)
    };
    html! {
        div.goal-guard {
            select id=(id) name={ "guard" (i) } aria-label={ "Measure " (i) " that must not get worse" } {
                option value="" { "Nothing" }
                // So is one that was just picked, when no measure can be read.
                @if !known(picked) { option value=(picked) selected { (openlens_engine::goals::kpi_info(picked).0) } }
                @if let Some(g) = gone { option value=(g.kpi) selected[g.kpi == picked] { (openlens_engine::goals::kpi_info(&g.kpi).0) } }
                @for c in ev.choices.iter().filter(|c| c.kpi != kpi) {
                    option value=(c.kpi) selected[c.kpi == picked] { (c.name) }
                }
            }
            input id=(limit) type="text" inputmode="decimal" name={ "guard" (i) "_limit" } placeholder="limit" autocomplete="off"
                aria-label={ "Its limit " (i) } value=[e.value(&limit, stored.as_deref())]
                aria-invalid=[e.invalid(&limit)] aria-describedby=[e.described_by(&limit)];
            (e.message(&limit))
        }
    }
}
