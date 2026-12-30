//! A setting that is edited in place (#1417): its line shows the value, and
//! *Edit* leads to the same page with that line open on its own form
//! (`?edit=<key>`). No script is needed, and one line is open at a time.

use maud::{Markup, html};

use crate::FormErrors;
use crate::rows::{SettingRow, setting_row};

/// The form of a line.
pub(crate) struct LineForm<'a> {
    /// Where it posts.
    pub action: &'a str,
    /// Its fields, labels and errors.
    pub fields: Markup,
    /// The main button.
    pub submit: &'a str,
    /// Other buttons of the same form; may be empty.
    pub more: Markup,
}

/// One line.
pub(crate) struct Line<'a> {
    /// Its name in the address: "address" for `?edit=address`.
    pub key: &'a str,
    /// "App address".
    pub label: &'a str,
    /// Its value now, in words. A secret says "stored" at most.
    pub value: Markup,
    /// A muted second line; may be empty.
    pub note: &'a str,
    /// Its form; none for a reader who may not change it.
    pub form: Option<LineForm<'a>>,
    /// Another action instead of a form; may be empty.
    pub action: Markup,
    /// On or off: the name in bold, the note under it, the switch on the right.
    pub switch: bool,
}

impl<'a> Line<'a> {
    /// A line that only shows a value.
    pub(crate) fn shown(key: &'a str, label: &'a str, value: Markup) -> Self {
        Self {
            key,
            label,
            value,
            note: "",
            form: None,
            action: html! {},
            switch: false,
        }
    }

    /// A line that is on or off. `button` posts the change; empty, the
    /// reader reads the word.
    pub(crate) fn switch(key: &'a str, label: &'a str, on: bool, button: Markup) -> Self {
        let action = if button.0.is_empty() {
            crate::list_cells::on_off(on)
        } else {
            button
        };
        Self {
            action,
            switch: true,
            ..Self::shown(key, label, html! {})
        }
    }
}

/// The head of a card: its title, an ⓘ when it has more to say, and what is
/// on the right (may be empty). `id` is the title's.
pub(crate) fn card_head(id: &str, title: &str, about: Option<Markup>, right: Markup) -> Markup {
    html! {
        div.card-head {
            h2 id=(id) { (title) }
            @if let Some(about) = about {
                (crate::glossary::bubble(&format!("{id}-about"), &format!("“{title}”"), about))
            }
            @if !right.0.is_empty() { div.card-right { (right) } }
        }
    }
}

/// A list in columns: the heads, then its lines. `class` gives the widths
/// (`--cols`). On a phone the heads go and the cells stack.
pub(crate) fn columns(class: &str, heads: &[&str], lines: Markup) -> Markup {
    html! {
        div class={ "lcols " (class) } {
            div.lcols-head aria-hidden="true" { @for h in heads { span { (h) } } }
            (lines)
        }
    }
}

/// The page that the lines are on.
#[derive(Clone, Copy)]
pub(crate) struct LinesOf<'a> {
    /// Its address, without `edit`.
    pub page: &'a str,
    /// The line open, by its key.
    pub open: Option<&'a str>,
    /// What was wrong with the form just posted: shown in the open line.
    pub errors: &'a FormErrors,
}

/// The address of the page with the line `key` open.
pub(crate) fn edit_href(page: &str, key: &str) -> String {
    let sep = if page.contains('?') { '&' } else { '?' };
    format!("{page}{sep}edit={key}#line-{key}")
}

/// The lines, one of them open at most.
pub(crate) fn setting_lines(of: LinesOf<'_>, lines: &[Line<'_>]) -> Markup {
    html! { dl.srows { @for l in lines { (line(of, l)) } } }
}

fn line(of: LinesOf<'_>, l: &Line<'_>) -> Markup {
    if let Some(form) = l.form.as_ref().filter(|_| of.open == Some(l.key)) {
        return open_line(of, l, form);
    }
    let edit = html! {
        @if l.form.is_some() {
            a.btn.ghost.sm href=(edit_href(of.page, l.key)) {
                "Edit" span.sr-only { ": " (l.label) }
            }
        }
        (l.action)
    };
    let id = format!("line-{}", l.key);
    if l.switch {
        return html! {
            div.srow.srow-sw id=(id) {
                dt { (l.label) }
                @if !l.value.0.is_empty() { dd { (l.value) } }
                @if !l.note.is_empty() { dd.srow-note { (l.note) } }
                @if !edit.0.is_empty() { dd.srow-act { (edit) } }
            }
        };
    }
    let row = SettingRow {
        label: l.label,
        value: l.value.clone(),
        note: l.note,
        action: edit,
    };
    setting_row(Some(&id), &row)
}

fn open_line(of: LinesOf<'_>, l: &Line<'_>, form: &LineForm<'_>) -> Markup {
    // A form of one field with the name of the line: it is seen once.
    let fields = &form.fields.0;
    let twice = fields.matches("<label").count() == 1
        && fields.contains(&format!("<label class=\"field\">{}", l.label));
    html! {
        div.srow.srow-open id={ "line-" (l.key) } {
            dt class=[twice.then_some("sr-only")] { (l.label) }
            dd {
                form method="post" action=(form.action) {
                    (of.errors.summary())
                    (form.fields)
                    div.line-foot {
                        button.btn.primary type="submit" { (form.submit) }
                        (form.more)
                        a.btn.ghost href=(of.page) { "Cancel" }
                    }
                }
            }
        }
    }
}

/// A closed line that leads to its content (`?edit=<key>`) instead of a
/// form of its own.
pub(crate) fn closed(page: &str, key: &str, label: &str, value: Markup, action: &str) -> Markup {
    let id = format!("line-{key}");
    let row = SettingRow {
        label,
        value,
        note: "",
        action: html! {
            a.btn.ghost.sm href=(edit_href(page, key)) { (action) span.sr-only { ": " (label) } }
        },
    };
    setting_row(Some(&id), &row)
}

/// An open line with any content: a preview, then its confirmation.
pub(crate) fn opened(key: &str, label: &str, content: Markup) -> Markup {
    html! {
        div.srow.srow-open id={ "line-" (key) } { dt { (label) } dd { (content) } }
    }
}

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used)]
    use super::*;

    fn two(open: Option<&str>, errors: &FormErrors, can: bool) -> String {
        let form = |field: &str| {
            can.then(|| LineForm {
                action: "/save",
                fields: html! { input name=(field); },
                submit: "Save",
                more: html! {},
            })
        };
        let line = |key, label, field| Line {
            form: form(field),
            ..Line::shown(key, label, html! { "now " (field) })
        };
        let of = LinesOf {
            page: "/p/a/settings",
            open,
            errors,
        };
        setting_lines(of, &[line("a", "First", "one"), line("b", "Second", "two")]).into_string()
    }

    #[test]
    fn one_line_opens_and_the_other_keeps_its_value() {
        let none = FormErrors::new();
        let closed = two(None, &none, true);
        assert!(!closed.contains("<form") && closed.contains("now one"));
        // The link leads to the line, open or not.
        assert!(closed.contains(r##"href="/p/a/settings?edit=b#line-b""##));
        assert!(closed.contains(r#"id="line-b""#));
        let html = two(Some("b"), &none, true);
        assert_eq!(html.matches("<form").count(), 1);
        assert!(html.contains(r#"name="two""#) && html.contains(r#"id="line-b""#));
        assert!(html.contains("now one") && !html.contains("now two"));
        // A key that no line has opens nothing.
        assert_eq!(two(Some("c"), &none, true), closed);
    }

    #[test]
    fn a_reader_who_may_not_change_it_opens_nothing() {
        let html = two(Some("a"), &FormErrors::new(), false);
        assert!(!html.contains("<form") && !html.contains("Edit"));
        assert!(html.contains("now one") && html.contains("now two"));
    }

    /// A switch says On or Off to who may not press it, and its name shows
    /// once when it is also the one of the only field.
    #[test]
    fn a_switch_and_a_single_field_are_said_once() {
        let none = FormErrors::new();
        let of = |open| LinesOf {
            page: "/p/a/settings",
            open,
            errors: &none,
        };
        let read = setting_lines(of(None), &[Line::switch("a", "First", true, html! {})]);
        assert!(read.0.contains("srow-sw") && read.0.contains(">On<"));
        let pressed = Line::switch("a", "First", true, html! { button { "press" } });
        let pressed = setting_lines(of(None), &[pressed]);
        assert!(pressed.0.contains("press") && !pressed.0.contains(">On<"));
        let named = |field: &str| Line {
            form: Some(LineForm {
                action: "/save",
                fields: html! { label.field { (field) input name="n"; } },
                submit: "Save",
                more: html! {},
            }),
            ..Line::shown("a", "First", html! { "now" })
        };
        let open = |field: &str| setting_lines(of(Some("a")), &[named(field)]).into_string();
        assert!(open("First").contains("<dt class=\"sr-only\">First</dt>"));
        assert!(open("Days").contains("<dt>First</dt>"));
    }

    #[test]
    fn an_error_shows_in_the_open_line() {
        let er = FormErrors::form("too long");
        let html = two(Some("a"), &er, true);
        assert!(html.contains("error-summary") && html.contains("Too long"));
        assert!(!two(None, &er, true).contains("error-summary"));
    }
}
