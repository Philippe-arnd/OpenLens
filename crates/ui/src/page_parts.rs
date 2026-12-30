//! Page parts of the v3 declutter (#1028 B6): settings as values with an
//! *Edit* ([`summary_card`]), the page header ([`page_header`]) and its
//! ⋯ menu ([`more_menu`]). Re-exported by `components`.

use crate::components::{ActionDialog, dialog_box};
use crate::icon;
use crate::page_head::{PageHead, page_head};
use maud::{Markup, html};

/// A form behind a summary card's *Edit* (v3 B6, #1028): the dialog,
/// its fields, and the other submit buttons of its foot (may be empty).
pub(crate) struct Edit<'a> {
    /// The dialog; its label reads as the verb ("Edit the project").
    pub dialog: ActionDialog<'a>,
    /// The form's fields, posted to the route the form always posted to.
    pub fields: Markup,
    /// More submit buttons beside the primary one.
    pub more: Markup,
}

/// Settings as their values (v3 B6, #1028): a card with one row per
/// setting, its label and its current value in plain words, and a quiet
/// *Edit* opening the form in a dialog ([`crate::components::action_dialog`]'s). A reader
/// without the right to change them (`edit` is `None`) sees the same rows
/// and no button. Secrets are never values: a row says "stored" at most.
pub(crate) fn summary_card(
    id: &str,
    glyph: &str,
    title: &str,
    rows: &[(&str, Markup)],
    edit: Option<&Edit<'_>>,
) -> Markup {
    let heading = format!("{id}-h");
    html! {
        section.card.wide.form-card id=(id) aria-labelledby=(heading) {
            div.section-head {
                h2 id=(heading) { (icon(glyph)) (title) }
                @if let Some(e) = edit {
                    button.btn.ghost.sm type="button" popovertarget=(e.dialog.id) {
                        (icon("edit")) "Edit" span.sr-only { " " (title) }
                    }
                }
            }
            dl.facts { @for (label, value) in rows { dt { (label) } dd { (value) } } }
        }
        @if let Some(e) = edit { (dialog_box(&e.dialog, e.fields.clone(), e.more.clone())) }
    }
}

/// A page's header (v3 B6, #1028): its title, one muted sentence, and on
/// the right what stays visible of its actions (one primary at most; a
/// [`more_menu`] for the rest). With a long explanation, [`page_head`].
pub(crate) fn page_header(title: &str, line: Markup, actions: Markup) -> Markup {
    page_head(&PageHead {
        title,
        about: None,
        line,
        actions,
    })
}

/// The ⋯ menu of a page header (v3 B6, #1028): a quiet icon button and
/// a native popover holding the page's secondary actions, links or
/// buttons, a destructive one last with the `danger` class (it still goes
/// through its confirmation). No script. A page may hold several, one per
/// line for example, each with its own `id`: the browser anchors a menu to
/// the button that opened it.
pub(crate) fn more_menu(id: &str, label: &str, items: Markup) -> Markup {
    html! {
        button.btn.ghost.more-btn type="button" popovertarget=(id) aria-label=(label) title=(label) { (icon("more")) }
        div.me-menu.more-menu id=(id) popover aria-label=(label) { (items) }
    }
}

/// What few readers need, in one quiet fold at the foot of a page: the parts
/// of `body` under their own titles, named in `note`. Open when one of them
/// has something to say that must be seen.
pub(crate) fn more_fold(note: &str, open: bool, body: Markup) -> Markup {
    html! {
        details.disclose.page-more open[open] {
            summary { h2 { "More" } span.muted.small { (note) } (icon("chev")) }
            div.body { (body) }
        }
    }
}

/// A part folded by a link: the page loads again by itself, so what is open
/// is in its address (`href` holds the other state).
pub(crate) fn fold_link(href: &str, label: &str, open: bool) -> Markup {
    html! {
        a.fold-link href=(href) aria-expanded=(open) { (icon("chev")) (label) }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::components::tests::dialog_of;

    /// A setting reads as its value; its Edit opens, by `popovertarget`,
    /// the dialog holding the form, which posts to its route; a failed
    /// post renders that dialog open (v3 B6). A reader without the right
    /// gets the values and no button.
    #[test]
    fn a_summary_card_shows_values_and_edits_them_in_a_dialog() {
        let edit = |open| Edit {
            dialog: ActionDialog {
                id: "zone-edit",
                icon: "edit",
                label: "Edit the zone",
                action: "/me",
                submit: "Save",
                note: html! {},
                open,
            },
            fields: html! { input name="timezone"; },
            more: html! { button name="action" value="test" { "Test" } },
        };
        let rows = [("Time zone", html! { "Europe/Paris" })];
        let html = summary_card("me", "users", "Profile", &rows, Some(&edit(false))).into_string();
        let card = &html[..html.find("</section>").unwrap()];
        assert!(
            card.contains("<dt>Time zone</dt><dd>Europe/Paris</dd>"),
            "{card}"
        );
        assert!(card.contains(r#"popovertarget="zone-edit""#) && !card.contains("<input"));
        let dialog = dialog_of(&html, "zone-edit");
        assert!(
            dialog.contains(" popover") && !dialog.contains(" open"),
            "{dialog}"
        );
        assert!(dialog.contains(r#"<form method="post" action="/me">"#));
        assert!(dialog.contains(r#"name="timezone""#) && dialog.contains(r#"value="test""#));
        let failed = summary_card("me", "users", "Profile", &rows, Some(&edit(true))).into_string();
        let dialog = dialog_of(&failed, "zone-edit");
        assert!(
            dialog.contains(" open") && dialog.contains(r#"formmethod="dialog""#),
            "{dialog}"
        );
        let read = summary_card("me", "users", "Profile", &rows, None).into_string();
        assert!(
            read.contains("Europe/Paris")
                && !read.contains("popovertarget")
                && !read.contains("<form")
        );
    }

    /// The ⋯ menu: an icon button with a name opening, by
    /// `popovertarget`, a native popover that holds the actions (no
    /// dialog, no script).
    #[test]
    fn the_more_menu_is_a_named_button_and_a_popover_of_actions() {
        let html = more_menu(
            "p-more",
            "More actions",
            html! {
                a href="/x.json" { "Export" }
                a.danger href="?confirm=forget" { "Forget…" }
            },
        )
        .into_string();
        let button = &html[..html.find("</button>").unwrap()];
        assert!(
            button.contains(r#"popovertarget="p-more""#)
                && button.contains(r#"aria-label="More actions""#)
        );
        assert!(button.contains("#i-more"));
        let menu = &html[html.find(r#"id="p-more""#).unwrap()..];
        assert!(menu.starts_with(r#"id="p-more" popover"#), "{menu}");
        assert!(
            menu.find("Export") < menu.find("Forget"),
            "destructive last"
        );
        assert!(!html.contains("<dialog") && !html.contains("<script"));
    }
}
