//! Product memory in the pages (#1092, D-235): the fields in which a person
//! says what they expect of a change.

use openlens_engine::commands::learnings::predictions::Direction;

use crate::*;

/// What a person expects of a change. After a refusal, `e` has what was
/// typed.
pub(crate) fn expect_fields(e: &FormErrors) -> Markup {
    html! {
        details open[!e.is_empty()] {
            summary.small { "Predict its effect (optional)" }
            div.form-grid {
                label.field { "What do you expect?"
                    select #expect-direction name="direction" aria-invalid=[e.invalid("expect-direction")] aria-describedby=[e.described_by("expect-direction")] {
                        option value="" { "No prediction" }
                        @for d in [Direction::Improve, Direction::Worsen, Direction::NoChange] {
                            option value=(d.word()) selected[e.value("expect-direction", None) == Some(d.word())] { (d.expected()) }
                        }
                    }
                    (e.message("expect-direction"))
                }
                label.field { "How sure are you (%)?"
                    input #expect-confidence type="number" name="confidence" min="0" max="100" step="1" value=[e.value("expect-confidence", None)]
                        aria-invalid=[e.invalid("expect-confidence")] aria-describedby=[e.described_by("expect-confidence")];
                    (e.message("expect-confidence"))
                }
                label.field { "By how much?"
                    input #expect-size type="number" name="size" min="0" step="any" value=[e.value("expect-size", None)]
                        aria-invalid=[e.invalid("expect-size")] aria-describedby=[e.described_by("expect-size")];
                    (e.message("expect-size"))
                    small { "In the metric's own unit: 0.05 for 5 points of a share." }
                }
            }
        }
    }
}
