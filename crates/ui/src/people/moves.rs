//! Who came and who left, period by period (#1348, #1349): the drawing that
//! Audience shows for the people and Accounts for the accounts.

use openlens_engine::use_shape::Growth;

use crate::bars::{Column, Part, columns};
use crate::draw::Tone;
use crate::*;

/// The first day of a period, on the axis: "12 Oct".
fn axis_day(day: &str) -> String {
    day.parse::<chrono::NaiveDate>()
        .map_or_else(|_| day.to_owned(), |d| d.format("%-d %b").to_string())
}

/// One column per period: above the line those who stayed, then those who
/// are new or back; under it those of the period before who did not come.
/// `label` is the sentence of the drawing.
pub(super) fn moves(label: &str, growth: &[Growth]) -> Markup {
    let texts: Vec<(String, String)> = growth
        .iter()
        .map(|g| (axis_day(&g.from), compact(g.active)))
        .collect();
    let part = |name, n: i64, tone| Part {
        name,
        value: n as f64,
        text: compact(n),
        tone,
    };
    let all: Vec<Column<'_>> = growth
        .iter()
        .zip(&texts)
        .map(|(g, (day, active))| Column {
            label: day,
            value: active,
            up: vec![
                part("stayed", g.stayed, Tone::Use),
                part("new or back", g.new + g.back, Tone::Better),
            ],
            down: vec![part("left", g.left, Tone::Lost)],
        })
        .collect();
    columns(label, &all)
}

/// What each colour of [`moves`] is, beside the title of its card.
pub(super) fn legend() -> Markup {
    html! {
        div.legend aria-hidden="true" {
            @for (name, tone) in [("New or back", Tone::Better), ("Stayed", Tone::Use), ("Left", Tone::Lost)] {
                span { svg class={ "colbars " (tone.class()) } width="12" height="12" { rect width="12" height="12" rx="3" {} } (name) }
            }
        }
    }
}
