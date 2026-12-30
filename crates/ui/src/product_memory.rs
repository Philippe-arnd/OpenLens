//! Product memory in the pages (#1092, D-235): the fields in which a person
//! says what they expect of a change.

use openlens_engine::commands::learnings::predictions::Direction;

use crate::*;

/// What a person expects of a change.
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
