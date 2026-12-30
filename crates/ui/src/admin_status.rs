//! *Status page* of the administration (#803, #1428): the page of the whole
//! server, and one line for each project it may show. Each change is one
//! project alone, so two people who change two of them both keep theirs.

use super::status_page::no_address;
use super::*;
use crate::project_settings::{switch_button, switch_form};
use crate::setting_line::{Line, LineForm, LinesOf, card_head, setting_lines};

const PAGE: &str = "/settings/status-page";

/// One project of the settings page.
#[derive(Debug, Clone, Default)]
pub struct InstanceStatusRow {
    /// Project id.
    pub project: String,
    /// The project's name.
    pub name: String,
    /// Its public name on the page; empty: the project's name.
    pub public_name: String,
    /// The environments its own page shows; `None` when that page is off.
    pub environments: Option<Vec<String>>,
    /// Its app address, when one is set.
    pub address: Option<String>,
    /// Its section name links to the app (D-147).
    pub link: bool,
    /// Its place among the projects chosen, from 1; `None`: not chosen.
    pub place: Option<usize>,
}

/// What the settings page shows.
#[derive(Debug, Clone, Default)]
pub struct InstanceStatusSettings<'a> {
    /// The page is on.
    pub enabled: bool,
    /// Its title.
    pub title: String,
    /// Its full address.
    pub url: String,
    /// The projects chosen in the page's order, then the others.
    pub rows: Vec<InstanceStatusRow>,
    /// Projects chosen at most.
    pub max: usize,
    /// The line open on its form.
    pub open: Option<&'a str>,
    /// A notice after saving.
    pub notice: Option<&'a str>,
    /// Why saving failed, and what was typed.
    pub errors: FormErrors,
}

/// "production, staging and beta".
fn and(words: &[String]) -> String {
    match words {
        [] => String::new(),
        [one] => one.clone(),
        [first @ .., last] => format!("{} and {last}", first.join(", ")),
    }
}

/// The form of one project shown: its public name, its link, its place.
fn project_form(r: &InstanceStatusRow, chosen: usize, er: &FormErrors) -> Markup {
    html! {
        input type="hidden" name="project" value=(r.project);
        label.field { "Public name"
            input type="text" name="name" value=(er.value("name", Some(&r.public_name)).unwrap_or_default()) placeholder=(r.name) maxlength="60";
            small { "Empty: the name of the project." }
        }
        div.field {
            label.check { input type="checkbox" name="link" value="on" checked[r.link]; " Link to your app" }
            @match &r.address {
                Some(a) => small { "It makes " (a) " public: the icon and the name on the page open it." },
                None => (no_address(&r.project)),
            }
        }
        label.field { "Place on the page"
            input type="number" name="place" value=[r.place] min="1" max=(chosen) required;
        }
    }
}

/// The line of a project.
fn project_line<'a>(
    r: &'a InstanceStatusRow,
    key: &'a str,
    note: &'a str,
    chosen: usize,
    v: &InstanceStatusSettings<'_>,
) -> Line<'a> {
    let (shown, full) = (r.place.is_some(), chosen >= v.max);
    let value = html! {
        @match &r.environments {
            Some(_) if shown => {
                @let named = !r.public_name.is_empty() && r.public_name != r.name;
                @let linked = r.link && r.address.is_some();
                @if named { "Shown as " (r.public_name) @if linked { ", with a link to the app" } }
                @else if linked { "With a link to the app" }
            }
            Some(_) => {}
            None => { span.muted { "Its own status page is off" } }
        }
    };
    let field = html! { input type="hidden" name="project" value=(r.project); };
    let label = format!("Show {}", r.name);
    let action = html! {
        @if r.environments.is_none() {
            a.btn.ghost.sm href={ "/p/" (url_enc(&r.project)) "/settings/sharing#status-page" } { "Turn it on" span.sr-only { ": " (r.name) } }
        } @else if shown || !full {
            (switch_form(PAGE, "show", &label, shown, field))
        } @else { (crate::list_cells::on_off(false)) }
    };
    let form = (shown && r.environments.is_some()).then(|| LineForm {
        action: PAGE,
        fields: project_form(r, chosen, &v.errors),
        submit: "Save",
        more: html! {},
    });
    Line {
        note,
        form,
        action,
        value,
        ..Line::switch(key, &r.name, shown, html! {})
    }
}

/// What a project's line says below its value: which environments are
/// public here, or become so.
fn project_note(r: &InstanceStatusRow) -> String {
    match (&r.environments, r.place) {
        (Some(e), Some(_)) => format!("Public here: {}.", and(e)),
        (Some(e), None) => format!("Turned on, {} becomes public here.", and(e)),
        (None, Some(_)) => "It comes back here when that page is on again.".to_owned(),
        (None, None) => String::new(),
    }
}

/// *Page*: on or off, and its title.
fn page_card(v: &InstanceStatusSettings<'_>, visible: usize) -> Markup {
    let of = LinesOf {
        page: PAGE,
        open: v.open,
        errors: &v.errors,
    };
    let lines = [
        Line {
            note: if v.enabled {
                ""
            } else {
                "Off: the page, its data, its badge and its feed answer that they do not exist."
            },
            value: html! { (v.url) },
            ..Line::switch(
                "page",
                "Show a public status page",
                v.enabled,
                switch_button(PAGE, "enabled", "Show a public status page", v.enabled),
            )
        },
        Line {
            form: Some(LineForm {
                action: PAGE,
                fields: html! {
                    label.field { "Title"
                        input type="text" name="title" value=(v.errors.value("title", Some(&v.title)).unwrap_or_default()) placeholder="Status" maxlength="60";
                        small { "At the top of the page and in its feed." }
                    }
                },
                submit: "Save",
                more: html! {},
            }),
            ..Line::shown("title", "Title", html! { (v.title) })
        },
    ];
    html! {
        section.card.wide #instance-status aria-labelledby="page-h" {
            (card_head("page-h", "Page", Some(html! { "Anyone can open it, without an account. It never shows an error or a person, nor the address of an app unless you link it. Each project shown is a section with what its own status page shows: its state, 90 days, announcements and maintenance. For a host name of its own, such as status.example.com, see the deploy guide." }), html! {}))
            (setting_lines(of, &lines))
            @if v.enabled {
                @if visible == 0 { p { "No project is shown yet, so the page answers that it does not exist." } }
                @else { p { a.btn href=(v.url) { "Open the page" } } }
            }
        }
    }
}

/// Administration → Status page.
#[must_use]
pub fn instance_status_settings(v: &InstanceStatusSettings<'_>) -> Markup {
    let chosen = v.rows.iter().filter(|r| r.place.is_some()).count();
    let on_page = |r: &&InstanceStatusRow| r.place.is_some() && r.environments.is_some();
    let visible = v.rows.iter().filter(on_page).count();
    let full = chosen >= v.max;
    let words: Vec<(String, String)> = v
        .rows
        .iter()
        .map(|r| (format!("p-{}", r.project), project_note(r)))
        .collect();
    let lines: Vec<Line<'_>> = v
        .rows
        .iter()
        .zip(&words)
        .map(|(r, (key, note))| project_line(r, key, note, chosen, v))
        .collect();
    let of = LinesOf {
        page: PAGE,
        open: v.open,
        errors: &v.errors,
    };
    // An error of a line that has no form shows above the cards.
    let above = v.open.is_none();
    layout(
        "Instance status page",
        None,
        html! {
            (crate::page_head::admin_head(html! { "A page that says whether your apps are up. Anyone can open it." }, html! { "One public page for all your apps" }, html! {}))
            @if let Some(n) = v.notice { (flash(n)) }
            @if above { (v.errors.summary()) }
            (page_card(v, visible))
            section.card.wide aria-labelledby="shows-h" {
                (card_head("shows-h", "What it shows", Some(html! { "A project needs its own status page first, in its settings, under Sharing." }), html! {}))
                @if full { p { "The page holds " (v.max) " projects at most. Take one off to show another." } }
                @if lines.is_empty() { p.muted { "No project yet." } } @else { (setting_lines(of, &lines)) }
            }
        },
    )
}

#[cfg(test)]
#[path = "admin_status_tests.rs"]
mod tests;
