//! A feature's quality targets (#1078): beside its name in the handbook, and
//! folded at the end of its page (#1365). No verdict (#1147): the owner set
//! the bar, and the engine says how the feature does against it.

use maud::{Markup, html};
use openlens_engine::feature_health::{DAYS, FeatureHealth, TargetCheck, targets};

/// How it does against its targets, as a tag beside its name: how many it
/// misses, or that it meets them all. Nothing without a target, nor when
/// one could not be checked: the tiles and the list say it.
pub(crate) fn target_tag(checks: &[TargetCheck]) -> Markup {
    let of = |state: &str| checks.iter().filter(|c| c.state == state).count();
    let (missed, met) = (of(targets::MISSED), of(targets::MET));
    html! {
        @if missed > 0 {
            " " span.tag.tone-bad { (missed) @if missed == 1 { " target missed" } @else { " targets missed" } }
        } @else if met > 0 && met == checks.len() {
            " " span.tag.tone-good { @if met == 1 { "Target met" } @else { "Targets met" } }
        }
    }
}

/// One target's row: its value in its state's tone, the state with the
/// target, and the sample behind it.
fn target_row(c: &TargetCheck) -> (String, &'static str, String, String) {
    let value = c.value.map_or_else(
        || "—".to_owned(),
        |v| targets::show_beside(c.measure, v, c.target),
    );
    let target = targets::show_target(c.measure, c.target);
    let (tone, state) = match c.state {
        targets::MET => ("tone-good", format!("met, its target is {target}")),
        targets::MISSED => ("tone-bad", format!("missed, its target is {target}")),
        _ => (
            "",
            c.why.as_ref().map_or_else(
                || format!("not checked, its target is {target}"),
                |w| format!("not checked ({target}): {w}"),
            ),
        ),
    };
    let on = match (c.measure, c.page.as_deref()) {
        (_, Some(p)) => format!("{p}, {} measurements", c.sample),
        ("rating", _) => format!("{} ratings", c.sample),
        _ => format!("{} sessions", c.sample),
    };
    (value, tone, format!("{}: {state}", c.label), on)
}

/// Its quality targets (#1078, D-173), each met, missed or not checked;
/// then the targets its last days support, stricter than its own today,
/// for the agent to write into the map once a person accepts them. The
/// map is edited in `openlens.features.yaml` or by the agent, not here.
pub(crate) fn targets(h: &FeatureHealth) -> Markup {
    let drafts = h.target_drafts.entries();
    if h.targets.is_empty() && drafts.is_empty() {
        return html! {};
    }
    html! {
        details.card.its-targets {
            summary { "Its targets" (target_tag(&h.targets)) }
            p.muted.small { "From the feature map, over the last " (DAYS) " days." }
            @if h.targets.is_empty() {
                p.empty-line { "No target in the feature map: nothing says how it should do." }
            } @else {
                ul.its-rows role="list" {
                    @for c in &h.targets {
                        @let (v, t, state, on) = target_row(c);
                        li {
                            code { (c.measure) }
                            span class={ "sp " (t) } { (v) }
                            span.lbl.why { (state) }
                            span.lbl { (on) }
                        }
                    }
                }
            }
            @if !drafts.is_empty() {
                p.small {
                    "Its last " (DAYS) " days support these targets: "
                    @for (i, (k, v)) in drafts.iter().enumerate() {
                        @if i > 0 { " · " }
                        code { (k) ": " (v) }
                    }
                    ". Your agent writes the ones you accept into the feature map."
                }
            }
        }
    }
}
