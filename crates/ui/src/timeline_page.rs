//! The Timeline page.

use super::*;

/// The timeline of changes (#267).
///
/// `pending` (`?confirm=delete&item=<note id>`): the dialog deleting that
/// note, shown to whoever may delete it (#681). `since`: what changed since
/// the reader last came, with their time zone (#1060).
pub fn timeline(
    p: &ProjectInfo<'_>,
    marks: &[Mark],
    releases_unread: bool,
    (me, admin): (&str, bool),
    today: &str,
    pending: Option<&Pending>,
    since: Option<(&openlens_engine::board_visit::SinceVisit, &str)>,
) -> Markup {
    let page = format!("/p/{}/timeline", p.id);
    let deleting = marks.iter().find_map(|m| match (m.id, &m.author_id) {
        (Some(id), Some(a))
            if (admin || a == me) && Pending::asks(pending, Confirm::Delete, &id.to_string()) =>
        {
            Some((m, id))
        }
        _ => None,
    });
    layout(
        "Timeline",
        Some(p),
        html! {
            div.heading { div {
                h1 { "Timeline" }
                p.muted { "What changed, last 90 days: releases, flag and survey changes, feature map pushes, alerts, and notes. Each day with a change is marked on the active people chart." }
            } }
            (crate::components::action_dialog(
                &crate::components::ActionDialog {
                    id: "add-note",
                    icon: "plus",
                    label: "Add a note",
                    action: &format!("/p/{}/timeline", p.id),
                    submit: "Add the note",
                    note: html! { "Anyone signed in can add one. It shows here and on the active people chart." },
                    open: false,
                },
                html! {
                    div.form-grid {
                        label.field { "Day" input type="date" name="day" value=(today) required; }
                        label.field.wide { "Note" input type="text" name="body" required maxlength="500" placeholder="Pricing page redesign shipped"; small { "Up to 500 characters." } }
                    }
                },
            ))
            @if let Some((s, tz)) = since {
                (crate::board::since::strip(p.id, &Filters { tz: tz.to_owned(), ..Filters::default() }, s))
            }
            @if releases_unread {
                p.alert role="alert" { "The releases could not be read now: they are not in this list." }
            }
            (crate::live_screens::timeline_table(p.id, marks, me, admin))
            @if let Some((m, id)) = deleting {
                (crate::detail::word_dialog("Delete this note?", html! { "“" (m.text) "” leaves the timeline and the active people chart." },
                    &format!("/p/{}/timeline/{id}/delete", p.id), Confirm::Delete, "Delete", &page))
            }
        },
    )
}
