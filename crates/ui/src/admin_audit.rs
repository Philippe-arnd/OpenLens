//! The Audit page of the administration.

use super::*;

/// The audit log (#230): who changed what, newest first.
pub fn audit(rows: &[(String, String, Option<String>, String, String)]) -> Markup {
    layout(
        "Audit log",
        None,
        html! {
            div.heading { div {
                h1 { "Audit log" }
                p.muted { "Every admin action: users, keys, settings, flags, surveys, feature maps, storage, exports and erasures. It can't be edited or deleted." }
            } }
            @if rows.is_empty() { (empty_state("shield", "Nothing logged yet: admin actions show up here as they happen.", None)) }
            @else {
                // The times are UTC (the log spans every project and its zone).
                (crate::tables::TableCard {
                    label: "Audit log",
                    head: html! {},
                    cols: &[
                        crate::tables::Col::Shown("Time (UTC)"), crate::tables::Col::Shown("Who"),
                        crate::tables::Col::Shown("Project"), crate::tables::Col::Shown("Action"),
                        crate::tables::Col::Shown("Detail"),
                    ],
                    body: crate::tables::day_rows(rows, |r| r.0.as_str(), "UTC", 5, |(_, who, proj, act, d), time| html! {
                        tr {
                            td.when.muted { (time) }
                            td.small { (who) }
                            td.small { (proj.as_deref().unwrap_or("—")) }
                            td { span.ev.ev-other.action { (act) } }
                            td.small { (d) }
                        }
                    }),
                    foot: html! { div.pager { span { (rows.len()) " entries · newest first · times in UTC" } } },
                }
                .render())
            }
        },
    )
}
