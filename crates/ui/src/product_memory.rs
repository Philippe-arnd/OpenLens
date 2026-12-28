//! Product memory in the pages (#1092, D-235): what was predicted of a
//! change next to what someone concluded, how well agents and people
//! predict, and the optional prediction of the Approve form.

use openlens_engine::commands::learnings::Tried;
use openlens_engine::commands::learnings::predictions::{Calibration, Direction, PredictionView};

use crate::*;

/// The predictions made on a change, one per line.
pub(crate) fn predicted(all: &[PredictionView]) -> Markup {
    html! {
        @for p in all { br; span.small { (p.line()) } }
    }
}

/// Under a ticket's measured effect: what someone concluded, and what was
/// predicted.
pub(crate) fn beside(t: Option<&Tried>) -> Markup {
    html! {
        @if let Some(t) = t {
            @if let Some(c) = &t.conclusion {
                br; span.small {
                    "Concluded: " strong { (openlens_engine::findings::words(&c.conclusion)) }
                    ", by " (c.by) ", " (openlens_engine::findings::day(&c.at)) ". " (c.reason)
                }
            }
            (predicted(&t.predictions))
        }
    }
}

/// How well each group predicts, under the tickets. Nothing before the
/// first prediction.
pub(crate) fn calibration(all: &[Calibration], predicted: bool) -> Markup {
    html! {
        @if predicted {
            section.card.wide aria-labelledby="calibration-h" {
                h2 #calibration-h { (icon("star")) "How well you predict" }
                p.small.muted { "The Brier score: 0 is always right and sure, 0.25 is what always saying 50% gives, 1 is always wrong and sure. A prediction is judged by the finding someone records on its ticket." }
                ul { @for c in all {
                    li {
                        (c.author.group()) ": "
                        @match c.brier {
                            Some(b) => { strong { (format!("{b:.2}")) } ", over " (c.judged) " judged predictions" }
                            None => { "not enough judged predictions (" (c.judged) " of the " (c.needed) " needed)" }
                        }
                    }
                } }
            }
        }
    }
}

/// The optional prediction of the Approve form.
pub(crate) fn expect_fields() -> Markup {
    html! {
        details {
            summary.small { "Predict its effect (optional)" }
            div.form-grid {
                label.field { "What do you expect?"
                    select name="direction" {
                        option value="" { "No prediction" }
                        @for d in [Direction::Improve, Direction::Worsen, Direction::NoChange] {
                            option value=(d.word()) { (d.expected()) }
                        }
                    }
                }
                label.field { "How sure are you (%)?"
                    input type="number" name="confidence" min="0" max="100" step="1";
                }
                label.field { "By how much?"
                    input type="number" name="size" min="0" step="any";
                    small { "In the metric's own unit: 0.05 for 5 points of a share." }
                }
            }
        }
    }
}
