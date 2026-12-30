//! The *Data* tab: look closer, export, one person, and the danger zone
//! (#1423).

use super::*;
use crate::rows::{SettingRow, setting_rows};
use crate::setting_line::card_head;

/// What each of the two dialogs says before the name is typed.
const ERASE: &str = "Its events, replays, people, subscriptions, uptime history and conversations with Ask go. The key, the settings, the features, the flags, the surveys and what your team wrote stay. The events that arrive later are received as before. There is no undo: only a backup brings the data back.";
const DELETE: &str = "Everything goes: its events, replays, source maps, people, flags, surveys, features, settings and key. Nothing stays, and its apps cannot send events any more. There is no undo: only a backup brings it back.";

/// *Data*. Admins only: an export holds every property of the events.
pub(super) fn data(p: &ProjectInfo<'_>, v: &SettingsView<'_>, base: &str) -> Markup {
    if !v.admin {
        return html! { section.card { p.muted { "Admins read, export and erase the data." } } };
    }
    let page = format!("{base}/data");
    html! {
        (look_closer(p))
        (take_out(p, v))
        (one_person(base, &v.errors))
        (danger(&page))
        @match v.confirm {
            Some(Confirm::EraseData) => {
                (crate::detail::confirm_dialog(&format!("Erase the data of {}?", p.name), html! { (ERASE) },
                    crate::detail::typed_form(&format!("{base}/erase-data"), p.name, "Erase the data", &page)))
            }
            Some(Confirm::Delete) => {
                (crate::detail::confirm_dialog(&format!("Delete the project {}?", p.name), html! { (DELETE) },
                    crate::detail::typed_form(&format!("{base}/delete"), p.name, "Delete the project", &page)))
            }
            _ => {}
        }
    }
}

/// *Look closer*.
fn look_closer(p: &ProjectInfo<'_>) -> Markup {
    let open = |href: String, what: &str| html! { a.btn.sm href=(href) { "Open" span.sr-only { ": " (what) } } };
    html! {
        section.card.wide aria-labelledby="closer-h" {
            (card_head("closer-h", "Look closer", None, html! {}))
            p.muted { "For the questions that no page answers." }
            (setting_rows(&[
                SettingRow {
                    label: "Count by anything",
                    value: html! { "Browser, country, role, page and more" },
                    note: "",
                    action: open(format!("/p/{}/breakdown?by=role", p.id), "Count by anything"),
                },
                SettingRow {
                    label: "SQL",
                    value: html! { "Read only" },
                    note: "Your coding agent can run the same queries.",
                    action: open(format!("/p/{}/sql", p.id), "SQL"),
                },
            ]))
        }
    }
}

/// *Take your data out*.
fn take_out(p: &ProjectInfo<'_>, v: &SettingsView<'_>) -> Markup {
    html! {
        section.card.wide aria-labelledby="export-h" {
            (card_head("export-h", "Take your data out", None, html! {}))
            p.muted { "One line per event. Up to 500,000 events a day." }
            form.form-line method="get" action={ "/p/" (p.id) "/export" } {
                label.field { "Day" input type="date" name="date" value=(v.yesterday) required; }
                button.btn type="submit" { (icon("download")) "Download the day" }
            }
            p.muted.small { "A UTC day: from midnight to midnight, UTC." }
        }
    }
}

/// *One person*: a request to see or to erase personal data. The form only
/// leads to the export, or to the confirmation on the person's page.
fn one_person(base: &str, er: &crate::FormErrors) -> Markup {
    html! {
        section.card.wide #person aria-labelledby="person-h" {
            (card_head("person-h", "One person", None, html! {}))
            p.muted { "Answers a request to see or to erase personal data." }
            form.form-line method="get" action={ (base) "/person" } {
                label.field { "Email or id" (er.message("person-id"))
                    input #person-id type="text" name="who" required maxlength="200" autocomplete="off" spellcheck="false"
                        value=[er.value("person-id", None)] aria-invalid=[er.invalid("person-id")] aria-describedby=[er.described_by("person-id")];
                }
                button.btn type="submit" name="to" value="export" { "Take out" }
                button.btn.danger-btn type="submit" name="to" value="erase" { "Erase…" }
            }
            p.muted.small { "The id that your app gives them. For many apps it is the email." }
        }
    }
}

/// The danger zone: the data alone, then the project.
fn danger(page: &str) -> Markup {
    let ask = |action, label: &str| {
        html! { a.btn.danger-btn href=(crate::detail::confirm_href(page, action)) { (label) } }
    };
    crate::detail::danger_zone(
        "data-danger",
        "Danger zone",
        html! {
            (crate::detail::danger_item("Erase the collected data",
                html! { "Keeps the project and what your team set up. Cannot be undone." },
                ask(Confirm::EraseData, "Erase the data…")))
            (crate::detail::danger_item("Delete the project",
                html! { "Its data, settings, features and key. Only a backup brings it back." },
                ask(Confirm::Delete, "Delete the project…")))
        },
    )
}
