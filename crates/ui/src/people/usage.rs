//! How people use the app over time, on People › Retention: the app's
//! rhythm (#1098).

use super::card;
use crate::*;
use openlens_engine::rhythm::{Interval, Rhythm};

/// "Weekly", or "Not known".
fn word(i: &Interval) -> &'static str {
    use openlens_engine::rhythm::Cadence;
    match i.rhythm {
        Some(Cadence::Daily) => "Daily",
        Some(Cadence::Weekly) => "Weekly",
        Some(Cadence::Monthly) => "Monthly",
        None => "Not known",
    }
}

/// "7.0 days (6.0 to 8.1)", or a dash.
fn days(i: &Interval) -> String {
    match (i.median_days, i.low, i.high) {
        (Some(m), Some(low), Some(high)) => format!("{m:.1} days ({low:.1} to {high:.1})"),
        _ => "—".to_owned(),
    }
}

/// How often people come back, to the app and to each feature.
pub(super) fn rhythm_card(r: &Rhythm) -> Markup {
    card(
        "rhythm-h",
        "How often they come back",
        html! { span.muted.small { "Last " (r.days) " days" } },
        html! {
            p { strong { (word(&r.app)) } ". " (r.note) }
            @if !r.features.is_empty() {
                div.scroll { table {
                    thead { tr {
                        th scope="col" { "Feature" }
                        th scope="col" { "Rhythm" }
                        th scope="col" { "Expected use" }
                        (th_num("Days between uses"))
                        (th_num("People counted"))
                    } }
                    tbody { @for f in &r.features {
                        tr {
                            th scope="row" { (f.name.as_deref().unwrap_or(&f.key)) }
                            td title=[f.interval.why.as_deref()] { (word(&f.interval)) }
                            td {
                                (f.declared.as_deref().unwrap_or("—"))
                                @if f.differs == Some(true) { " " span.tag { "differs" } }
                            }
                            td.num { (days(&f.interval)) }
                            td.num { (compact(f.interval.sample)) span.muted { " of " (compact(f.interval.used_by)) } }
                        }
                    } }
                } }
            }
            p.muted.small { "The middle value, over the people active on " (openlens_engine::rhythm::MIN_ACTIVE_DAYS) " days or more, of the days between two uses, with its 95% range." }
            @if !r.unavailable_days.is_empty() {
                p.muted.small { (r.unavailable_days.len()) " older days could not be counted: their events are gone." }
            }
        },
    )
}
