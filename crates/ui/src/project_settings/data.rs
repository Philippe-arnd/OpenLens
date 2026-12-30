//! The *Data* tab: explore, export, delete.

use super::*;

/// *Data*: explore, export, and the project's deletion. Admins only: the
/// export holds every event property.
pub(super) fn data(p: &ProjectInfo<'_>, v: &SettingsView<'_>, base: &str) -> Markup {
    html! {
        @if !v.admin { section.card { p.muted { "Admins explore and export the data." } } }
        @if v.admin {
            section.card.wide {
                h2.violet { (icon("code")) "Explore the data" }
                p { a.btn href={ "/p/" (p.id) "/sql" } { "Read-only SQL" } " " a.btn href={ "/p/" (p.id) "/breakdown?by=role" } { "Break down" } }
            }
            form.card.wide.form-card method="get" action={ "/p/" (p.id) "/export" } aria-labelledby="export-h" {
                div.section-head { h2 #export-h { (icon("download")) "Export" } }
                div.form-grid {
                    label.field { "Day" input type="date" name="date" value=(v.yesterday) required; small { "A UTC day: one partition of events." } }
                }
                (form_foot("Download NDJSON", html! { "One line per event of that day, up to 500,000." }))
            }
            @let page = format!("{base}/data");
            @let what = "Removes its events, replays, source maps, people, flags, surveys and feature map. There is no undo (backups excepted).";
            (crate::detail::danger_zone("data-danger", "Danger zone", crate::detail::danger_item("Delete the project",
                html! { (what) },
                html! { a.btn.danger-btn href=(crate::detail::confirm_href(&page, Confirm::Delete)) { "Delete the project…" } })))
            @if v.confirm == Some(Confirm::Delete) {
                (crate::detail::confirm_dialog(&format!("Delete {}?", p.name), html! { (what) },
                    crate::detail::typed_form(&format!("{base}/delete"), p.name, "Delete forever", &page)))
            }
        }
    }
}
