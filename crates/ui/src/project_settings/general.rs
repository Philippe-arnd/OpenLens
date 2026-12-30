//! The *General* tab: name, app address, setup progress.

use super::*;

/// *General*: the setup steps while some are left, then the project's
/// name and address as values, edited in a dialog (v3 B6).
pub(super) fn general(p: &ProjectInfo<'_>, v: &SettingsView<'_>, base: &str) -> Markup {
    use crate::components::{ActionDialog, Edit, summary_card};
    let er = &v.errors;
    let detected = html! {
        "The app address gives the project its icon (the app's favicon). Empty: "
        @match v.detected_url { Some(u) => { "detected from pageviews, " span.mono { (u) } "." }, None => "detected from pageviews once some arrive." }
    };
    let address = html! {
        @match (v.app_url, v.detected_url) {
            (Some(u), _) => span.mono { (u) },
            (None, Some(u)) => { span.mono { (u) } span.muted { " · detected from pageviews" } },
            (None, None) => span.muted { "Not known yet: detected once pageviews arrive" },
        }
    };
    let edit = v.admin.then(|| Edit {
        dialog: ActionDialog {
            id: "project-edit",
            icon: "edit",
            label: "Edit the project",
            action: base,
            submit: "Save",
            note: html! { "Changes apply to every board of this project." },
            open: !er.is_empty(),
        },
        fields: html! {
            (er.summary())
            div.form-grid {
                label.field { "Name" (er.message("project-name"))
                    input #project-name type="text" name="name" value=[er.value("project-name", Some(p.name))] required maxlength="80"
                        aria-invalid=[er.invalid("project-name")] aria-describedby=[er.described_by("project-name")]; }
                label.field { "App address"
                    (er.message("project-url"))
                    input #project-url type="url" name="app_url" value=[er.value("project-url", v.app_url)] placeholder=(v.detected_url.unwrap_or("https://app.example.com")) maxlength="200"
                        aria-invalid=[er.invalid("project-url")] aria-describedby=[er.described_by("project-url")];
                    small { (detected) }
                }
            }
        },
        more: html! {},
    });
    html! {
        @if !v.setup.is_empty() && !setup_complete(&v.setup) {
            (setup_progress(&v.setup, Some(&format!("/p/{}/setup", url_enc(p.id)))))
        }
        // Links to `#project` land on the card, for admins and viewers.
        (summary_card("project", "gear", "Project", &[("Name", html! { (p.name) }), ("App address", address)], edit.as_ref()))
    }
}
