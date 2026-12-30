//! How much the app is up, on the Uptime page (#560, D-078, #1373): the
//! three periods and the time its goal allows, then behind *More* one tile
//! per window and environment (what the figure leaves out in its foot) and
//! the error budget with its burn rate. For admins, the dialog of the goal.

use openlens_engine::maintenance::length;
use openlens_engine::slo::{Report, Slo, WindowFigure};

use super::*;
use crate::draw::Tone;

/// The card.
#[derive(Debug, Clone, Default)]
pub struct AvailabilityView {
    /// One report per environment, production first.
    pub reports: Vec<Report>,
    /// When the targets cannot be read: where it is said how to start them
    /// again.
    pub repair: Option<&'static str>,
    /// The reader may set targets.
    pub admin: bool,
}

fn window_name(label: &str) -> &'static str {
    match label {
        "24h" => "Last 24 hours",
        "7d" => "Last 7 days",
        "30d" => "Last 30 days",
        "90d" => "Last 90 days",
        "month" => "This month",
        "last_month" => "Last month",
        "365d" => "Last 365 days",
        _ => "Window",
    }
}

/// A window's length in words, for "measuring, X of …".
fn span_words(label: &str) -> &'static str {
    match label {
        "24h" => "24 h",
        "7d" => "7 days",
        "30d" => "30 days",
        "90d" => "90 days",
        "month" => "this month so far",
        "last_month" => "last month",
        "365d" => "365 days",
        _ => "the window",
    }
}

/// The availability in percent without its sign: three decimals once
/// the window is fully measured, else two (D-145); `None` while too
/// little is measured.
pub(crate) fn figure_number(w: &WindowFigure) -> Option<String> {
    let digits: usize = if w.fully_measured { 3 } else { 2 };
    w.availability
        .map(|a| openlens_engine::shares::availability(a, digits))
}

/// "measuring, X of 24 h" while the window has some measured time but
/// too little for a figure (D-145).
pub(crate) fn measuring(w: &WindowFigure) -> Option<String> {
    (w.availability.is_none() && w.measured_seconds > 0).then(|| {
        format!(
            "measuring, {} of {}",
            length(w.measured_seconds),
            span_words(w.label)
        )
    })
}

fn percent(a: Option<f64>, digits: usize) -> String {
    a.map_or_else(
        || "—".into(),
        |a| format!("{}%", openlens_engine::shares::availability(a, digits)),
    )
}

fn burn(b: Option<f64>) -> String {
    b.map_or_else(|| "—".into(), |b| format!("{b:.1}×"))
}

/// What a figure covers, for the tile's foot.
fn covers(w: &WindowFigure) -> String {
    let mut parts = Vec::new();
    if let Some(m) = measuring(w) {
        parts.push(m);
    } else if w.unmeasured_seconds > 0 {
        parts.push(format!("not measured: {}", length(w.unmeasured_seconds)));
    }
    if w.maintenance_seconds > 0 {
        parts.push(format!(
            "maintenance left out: {}",
            length(w.maintenance_seconds)
        ));
    }
    if parts.is_empty() {
        if w.measured_seconds > 0 {
            "all of it measured".into()
        } else {
            "nothing measured yet".into()
        }
    } else {
        parts.join(" · ")
    }
}

fn tile(w: &WindowFigure) -> Markup {
    let n = w.incidents;
    html! {
        div.card.kpi {
            div.kpi-head { span { (window_name(w.label)) } }
            div.kpi-value {
                @match figure_number(w) {
                    Some(a) => { (a) small { "%" } }
                    None => { "—" }
                }
            }
            div.kpi-foot {
                span { (covers(w)) }
                span {
                    (n) (if n == 1 { " incident" } else { " incidents" })
                    @if let Some(p) = w.p95_ms { " · p95 " (p) " ms" }
                }
            }
        }
    }
}

/// `digits`: of the 30-day availability (D-145).
fn budget_card(env: &str, s: &Slo, digits: usize) -> Markup {
    let (tone, word) = if s.spent() {
        ("bad", "Budget spent")
    } else {
        ("good", "Within budget")
    };
    // The meter is SVG (no style attribute under the CSP): spent over
    // budget, in hundredths.
    let width = if s.budget_seconds > 0 {
        (s.spent_seconds.min(s.budget_seconds) * 100 / s.budget_seconds).clamp(0, 100)
    } else {
        100
    };
    html! {
        div.card.budget {
            div.section-head {
                h3 { "Error budget · " (env) " · target " (format!("{:.3}%", s.target * 100.0)) " over 30 days" }
                span class={ "tag tone-" (tone) } { (word) }
            }
            p {
                "Now " strong { (percent(s.availability, digits)) } ". The target allows " strong { (length(s.budget_seconds)) } " of downtime: "
                (length(s.spent_seconds)) " spent, " strong { (length(s.left_seconds)) } " left."
            }
            svg.budget-meter viewBox="0 0 100 6" preserveAspectRatio="none" role="img" aria-label=(format!("{width}% of the error budget spent")) {
                rect.track x="0" y="0" width="100" height="6" rx="3" {}
                rect class={ "fill tone-" (tone) } x="0" y="0" width=(width) height="6" rx="3" {}
            }
            p.muted.small {
                "Burn rate: last hour " (burn(s.burn_1h)) ", last day " (burn(s.burn_1d))
                ". At 1× the budget lasts exactly 30 days. "
                @if let Some(d) = s.days_left() { "At the last day's rate, what is left lasts " (format!("{d:.1}")) " days. " }
                "An alert goes out when it is spent. To be told days ahead, add an alert rule on the error budget."
            }
        }
    }
}

/// The dialog that sets or removes an environment's goal, for an admin.
pub(crate) fn target_dialog(project: &str, v: &AvailabilityView) -> Markup {
    crate::components::dialog_box(
        &crate::components::ActionDialog {
            id: "set-target",
            icon: "task",
            label: "Set an uptime goal",
            action: &format!("/p/{project}/uptime/target"),
            submit: "Save",
            note: html! { "With a goal, this page says how much time down it allows and how much is left. An alert goes out when none is left." },
            open: false,
        },
        html! {
            div.form-grid {
                label.field { "Environment"
                    select name="environment" {
                        @for r in &v.reports { option value=(r.environment) { (r.environment) } }
                    }
                    small { "One goal per environment." }
                }
                label.field { "Up at least (%)"
                    input type="number" name="target" min="50" max="99.999" step="0.001" placeholder="99.9";
                    small { "Over the last 30 days, from 50 to 99.999. Empty removes the goal." }
                }
            }
        },
        html! {},
    )
}

/// One figure of *How much it is up*.
fn figure(w: &WindowFigure, state: Markup, tone: Tone) -> Markup {
    html! {
        div class={ "up-fig " (tone.class()) } {
            div.muted { (window_name(w.label)) }
            div.up-n { @match figure_number(w) { Some(a) => strong { (a) "%" }, None => strong.muted { "—" } } }
            (state)
            div.muted.small { (covers(w)) }
        }
    }
}

/// What the owner's goal says of the last 30 days: its colour and words.
/// Without a figure nothing is said.
fn against(s: &Slo) -> Option<(Tone, &'static str)> {
    if s.spent() {
        Some((Tone::Worse, "Over the time the goal allows"))
    } else {
        s.availability
            .map(|_| (Tone::Better, "Within the time the goal allows"))
    }
}

/// *How much it is up* (#1373): production over 24 hours, 7 and 30 days,
/// then the time down that its goal allows, used and left.
pub(crate) fn how_much(v: &AvailabilityView) -> Markup {
    let production = v
        .reports
        .iter()
        .find(|r| r.environment == openlens_engine::maintenance::PRODUCTION);
    let slo = production.and_then(|r| r.slo.as_ref());
    html! {
        section.card.wide.how-much id="availability" aria-labelledby="availability-h" {
            div.section-head {
                h2 #availability-h { "How much it is up" (crate::glossary::bubble("up-i", "How much it is up", html! {
                    "Time up over time measured, for production. Time without a check counts neither way, and planned maintenance is left out. A number shows once half of its period was checked, with three decimals once all of it was."
                })) }
                @if v.admin && v.repair.is_none() {
                    button.btn.sm.ghost type="button" popovertarget="set-target" { (if slo.is_some() { "Change the goal" } else { "Set a goal" }) }
                }
            }
            @match production {
                None => p.muted { "These numbers cannot be read now." },
                Some(r) => div.up-figs {
                    @for w in r.windows.iter().filter(|w| ["24h", "7d", "30d"].contains(&w.label)) {
                        @let said = slo.filter(|_| w.label == "30d").and_then(against);
                        (figure(w, html! { @if let Some((tone, words)) = said { (crate::rows::state(words, tone)) } }, said.map_or(Tone::Use, |s| s.0)))
                    }
                },
            }
            @if let Some(how) = v.repair {
                p.notice role="status" {
                    (openlens_engine::slo::TARGETS_UNREAD) " It stays so until an admin of every project starts them again. "
                    a href=(how) { "How to do it" }
                }
            } @else if let Some(s) = slo {
                @let tone = if s.spent() { Tone::Worse } else { Tone::Use };
                div.up-left {
                    p {
                        "The goal, " (format!("{}% or more", percent_plain(s.target))) ", allows " strong { (length(s.budget_seconds)) } " down in 30 days. "
                        strong { (length(s.spent_seconds)) } " are used."
                    }
                    (crate::draw::thin_bar(crate::draw::ratio(s.spent_seconds as f64, s.budget_seconds as f64), tone))
                    p.small { @if s.spent() { "Nothing is left." } @else { strong { (length(s.left_seconds)) } " left." } }
                }
            } @else if production.is_some() {
                p.up-left.muted { "No goal is set. With one, this page says how much time down it allows, and how much is left." }
            }
        }
    }
}

/// A goal as its owner wrote it: `99.9`, `99.95`.
fn percent_plain(target: f64) -> String {
    let s = format!("{:.3}", target * 100.0);
    s.trim_end_matches('0').trim_end_matches('.').to_owned()
}

/// Every figure of each environment, and how fast its allowed time goes.
pub fn availability_card(v: &AvailabilityView) -> Markup {
    html! {
        section.availability id="figures" aria-labelledby="figures-h" {
            h2 #figures-h { "Every period and environment" }
            @for r in &v.reports {
                h3 { (r.environment) }
                div.kpis { @for w in &r.windows { (tile(w)) } }
                @if let Some(s) = &r.slo {
                    @let full = r.windows.iter().any(|w| w.label == "30d" && w.fully_measured);
                    (budget_card(&r.environment, s, if full { 3 } else { 2 }))
                }
            }
        }
    }
}
