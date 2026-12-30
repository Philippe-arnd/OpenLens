//! *Read first* in a release's line (#1089, D-247): the guardrails
//! recorded for a release's commit before it shipped, each with its value
//! then. Numbers only, never a verdict. From `releases.list`'s `armed`.

use super::*;
use openlens_engine::impact::{ArmedRelease, State};

/// The guardrails of one release, or why it has none.
pub(crate) fn of(r: &ArmedRelease) -> Markup {
    html! {
        @if r.armed.guardrails.is_empty() {
            (nothing(r.armed.state))
        } @else {
            span.muted.small { "The features it touched, over the " (r.armed.days) " days before it:" }
            ul {
                @for g in &r.armed.guardrails {
                    li { code { (g.feature) } " " (g.label) ": " (g.value()) }
                }
            }
        }
    }
}

/// Why a release has no guardrail.
fn nothing(s: State) -> &'static str {
    match s {
        State::Touched => "Nothing could be read for the features it touched.",
        State::NoFeature => "It touched no feature of the map.",
        State::NoPaths => "Not known: no feature of the map declared its code paths.",
        State::NoMap => "Not known: the project had no feature map.",
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use openlens_engine::impact::{Armed, Guardrail};

    #[test]
    fn a_release_lists_its_guardrails_or_says_why_it_has_none() {
        let one = |release: &str, state: State, guardrails: Vec<Guardrail>| ArmedRelease {
            release: release.into(),
            armed: Armed {
                commit: "aaaaaaa1".into(),
                at: 0,
                days: 30,
                state,
                guardrails,
                features: Vec::new(),
            },
        };
        let g = Guardrail {
            feature: "export".into(),
            measure: "completion".into(),
            label: "Task <completion>".into(),
            baseline: Some(0.8),
            sample: 140,
            interval: Some((0.7, 0.9)),
            target: None,
        };
        let html = of(&one("v2", State::Touched, vec![g])).into_string();
        assert!(html.contains("80% of 140 sessions"), "{html}");
        assert!(html.contains("Task &lt;completion&gt;"), "{html}");
        let html = of(&one("v1", State::NoFeature, Vec::new())).into_string();
        assert!(html.contains("touched no feature"), "{html}");
    }
}
