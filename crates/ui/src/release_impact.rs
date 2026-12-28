//! *Read first* on the Releases page (#1089, D-247): the guardrails
//! recorded for a release's commit before it shipped, each with its value
//! then. Numbers only, never a verdict. From `releases.list`'s `armed`.

use super::*;
use openlens_engine::impact::{ArmedRelease, State};

/// Releases shown.
const SHOWN: usize = 5;

/// The card; nothing when no release has an impact recorded.
pub(crate) fn card(armed: &[ArmedRelease]) -> Markup {
    html! {
        @if !armed.is_empty() {
            section.card.wide aria-labelledby="rel-impact-h" {
                h2 #rel-impact-h { "Read first" }
                p.muted.small { "The measures of the features each release touched, with their values from before it. Compare them with the release's own numbers." }
                @for (i, r) in armed.iter().take(SHOWN).enumerate() {
                    details open[i == 0] {
                        summary { code { (r.release) } " " span.muted.small { "values over " (r.armed.days) " days before it" } }
                        @if r.armed.guardrails.is_empty() {
                            p.small { (nothing(r.armed.state)) }
                        } @else {
                            ul {
                                @for g in &r.armed.guardrails {
                                    li { code { (g.feature) } " " (g.label) ": " (g.value()) }
                                }
                            }
                        }
                    }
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
        assert!(card(&[]).into_string().is_empty());
        let g = Guardrail {
            feature: "export".into(),
            measure: "completion".into(),
            label: "Task <completion>".into(),
            baseline: Some(0.8),
            sample: 140,
            interval: Some((0.7, 0.9)),
            target: None,
        };
        let html = card(&[
            one("v2", State::Touched, vec![g]),
            one("v1", State::NoFeature, Vec::new()),
        ])
        .into_string();
        assert!(html.contains("80% of 140 sessions"), "{html}");
        assert!(html.contains("Task &lt;completion&gt;"), "{html}");
        assert!(html.contains("touched no feature"), "{html}");
    }
}
