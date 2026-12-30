//! The lines of UI v4 (#1303): a line of a list that opens in place, a
//! setting and its value, the choices of a list or of a form, a state in
//! words, a text to copy.
//!
//! Every part works without a script. Nothing is computed here: the texts
//! come written and the links whole, filters kept.

use maud::{Markup, html};

use crate::draw::Tone;
use crate::icon;

/// A state in words with its icon: "Works", "Failed", "Not checked". The
/// icon and the words say what the colour says.
#[must_use]
pub fn state(words: &str, tone: Tone) -> Markup {
    html! { span class={ "state-words " (tone.class()) } { (icon(tone.icon())) (words) } }
}

/// The first cell of a line: its title in bold and one muted line under it
/// (may be empty).
#[must_use]
pub fn line_title(title: &str, note: &str) -> Markup {
    html! {
        span.ll-title {
            strong { (title) }
            @if !note.is_empty() { " " span.muted.small { (note) } }
        }
    }
}

/// [`line_title`] when the title is a name from the app's code: a path, a
/// flag, a route.
#[must_use]
pub fn code_title(title: &str, note: &str) -> Markup {
    html! {
        span.ll-title {
            strong { code { (title) } }
            @if !note.is_empty() { " " span.muted.small { (note) } }
        }
    }
}

/// A line of a list that opens in place.
#[derive(Debug, Clone)]
pub struct ListLine<'a> {
    /// Its element id, for a link that leads to it.
    pub id: Option<&'a str>,
    /// The line itself, cell by cell ([`line_title`] first). No link, no
    /// button and no field: a summary is itself a button.
    pub cells: Markup,
    /// What it shows when open: labels and values.
    pub facts: Vec<(&'a str, Markup)>,
    /// The links and buttons under the facts; may be empty.
    pub actions: Markup,
    /// Rendered open.
    pub open: bool,
}

/// A line that opens in place with Enter, Space or a click.
#[must_use]
pub fn list_line(l: &ListLine<'_>) -> Markup {
    list_line_with(l, &html! {})
}

/// [`list_line`] with `more` between the facts and the actions: what is too
/// wide for a fact, such as a table.
#[must_use]
pub fn list_line_with(l: &ListLine<'_>, more: &Markup) -> Markup {
    html! {
        details.lline id=[l.id] open[l.open] {
            summary { (l.cells) (icon("chev")) }
            div.ll-more {
                @if !l.facts.is_empty() {
                    dl.ll-facts { @for (label, value) in &l.facts { div { dt { (label) } dd { (value) } } } }
                }
                (more)
                @if !l.actions.0.is_empty() { div.ll-actions { (l.actions) } }
            }
        }
    }
}

/// The same line when it leads to a page: the whole line is the link.
#[must_use]
pub fn link_line(href: &str, cells: Markup) -> Markup {
    html! { a.lline href=(href) { (cells) (icon("right")) } }
}

/// One setting: its label, its value, and one quiet action.
#[derive(Debug, Clone)]
pub struct SettingRow<'a> {
    /// "App address".
    pub label: &'a str,
    /// Its value now, in words. A secret says "stored" at most.
    pub value: Markup,
    /// A muted second line; may be empty.
    pub note: &'a str,
    /// One quiet button or link ([`edit_button`]); empty for a reader who
    /// may not change it.
    pub action: Markup,
}

/// Settings as a list of rows. On a phone the label goes above its value.
#[must_use]
pub fn setting_rows(rows: &[SettingRow<'_>]) -> Markup {
    html! { dl.srows { @for r in rows { (setting_row(None, r)) } } }
}

/// One row of [`setting_rows`], with the id that a link leads to.
pub(crate) fn setting_row(id: Option<&str>, r: &SettingRow<'_>) -> Markup {
    html! {
        div.srow id=[id] {
            dt { (r.label) }
            dd { (r.value) }
            @if !r.note.is_empty() { dd.srow-note { (r.note) } }
            @if !r.action.0.is_empty() { dd.srow-act { (r.action) } }
        }
    }
}

/// The quiet *Edit* of a row, which opens the dialog `dialog`. A screen
/// reader hears what it edits.
#[must_use]
pub fn edit_button(dialog: &str, what: &str) -> Markup {
    html! {
        button.btn.ghost.sm type="button" popovertarget=(dialog) { "Edit" span.sr-only { " " (what) } }
    }
}

/// One choice that changes the address.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Choice<'a> {
    /// "New".
    pub label: &'a str,
    /// How many it holds, as written; none to leave it out.
    pub count: Option<&'a str>,
    /// Its address, with the filters in use.
    pub href: &'a str,
    /// The one in use.
    pub on: bool,
}

fn choices(class: &str, label: &str, all: &[Choice<'_>]) -> Markup {
    html! {
        nav class=(class) aria-label=(label) {
            @for c in all {
                a href=(c.href) aria-current=[c.on.then_some("true")] {
                    (c.label) @if let Some(n) = c.count { " " span.num { (n) } }
                }
            }
        }
    }
}

/// Filters of a list as pills. `label` says what they filter.
#[must_use]
pub fn pills(label: &str, all: &[Choice<'_>]) -> Markup {
    choices("pills", label, all)
}

/// Two or three views of the same thing, side by side.
#[must_use]
pub fn segmented(label: &str, all: &[Choice<'_>]) -> Markup {
    choices("segs", label, all)
}

/// One choice among several that only change the order or the scope of a
/// list: a button that says the one in use and opens the others. `id` is the
/// menu's.
#[must_use]
pub fn choice_menu(id: &str, label: &str, all: &[Choice<'_>]) -> Markup {
    let now = all.iter().find(|c| c.on).map_or(label, |c| c.label);
    html! {
        button.btn.pick type="button" popovertarget=(id) { span.sr-only { (label) ": " } (now) (icon("chev")) }
        nav.me-menu.more-menu id=(id) popover aria-label=(label) {
            @for c in all { a href=(c.href) aria-current=[c.on.then_some("true")] { (c.label) } }
        }
    }
}

/// The same choice inside a form: radio buttons called `name`, each a
/// `(value, label)`, `current` checked.
#[must_use]
pub fn segmented_field(legend: &str, name: &str, all: &[(&str, &str)], current: &str) -> Markup {
    html! {
        fieldset.seg {
            legend.sr-only { (legend) }
            @for (value, label) in all {
                label { input type="radio" name=(name) value=(value) checked[*value == current]; (label) }
            }
        }
    }
}

/// A filter in use, as a word with a cross; `href` is the page without it.
#[must_use]
pub fn filter_pill(label: &str, href: &str) -> Markup {
    html! {
        a.pill-off href=(href) { span.sr-only { "Remove the filter " } (label) (icon("close")) }
    }
}

/// A switch in a form.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct SwitchRow<'a> {
    /// The field's name; on, it sends `on`.
    pub name: &'a str,
    /// What it turns on.
    pub label: &'a str,
    /// A muted second line; may be empty.
    pub note: &'a str,
    /// Its state.
    pub on: bool,
    /// Why it cannot be changed; none when it can.
    pub locked: Option<&'a str>,
}

/// A switch with its label, its state in a word, and the reason when it is
/// locked. A locked switch sends nothing.
#[must_use]
pub fn switch_row(s: &SwitchRow<'_>) -> Markup {
    html! {
        label.switch.swrow {
            input type="checkbox" role="switch" name=(s.name) value="on" checked[s.on] disabled[s.locked.is_some()];
            span.sw-word aria-hidden="true" { span.on { "On" } span.off { "Off" } }
            span {
                b { (s.label) }
                @if !s.note.is_empty() { " " small { (s.note) } }
                @if let Some(why) = s.locked { " " small { (why) } }
            }
        }
    }
}

/// A search field that sends its form by GET.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Search<'a> {
    /// The page's path.
    pub action: &'a str,
    /// The parameter's name.
    pub name: &'a str,
    /// What it searches: "Find a person or an account".
    pub label: &'a str,
    /// What was searched.
    pub value: &'a str,
    /// The filters in use, sent again.
    pub kept: &'a [(&'a str, &'a str)],
}

/// The search field above a list.
#[must_use]
pub fn search(s: &Search<'_>) -> Markup {
    html! {
        form.search-row method="get" action=(s.action) role="search" data-autosubmit {
            @for (k, v) in s.kept { input type="hidden" name=(k) value=(v); }
            input type="search" name=(s.name) value=(s.value) aria-label=(s.label) placeholder=(s.label);
            button.btn type="submit" { "Search" }
        }
    }
}

/// The link to the next lines of a list; `href` keeps the filters.
#[must_use]
pub fn show_more(href: &str, label: &str) -> Markup {
    html! { p.show-more { a.btn href=(href) { (label) } } }
}

/// A card whose numbers are being counted: what it will show, and when.
#[must_use]
pub fn being_counted(title: &str, line: &str) -> Markup {
    html! {
        section.card { h2 { (title) } p.muted { (icon("clock")) " " (line) } }
    }
}

/// A text to give to an agent, in a block that one click selects whole.
/// The *Copy* button is added by a script when the browser can copy. `id`
/// is the block's; `label` says what the text is. The page adds
/// `copy_button::script()` once, however many texts it has.
#[must_use]
pub fn copy_text(id: &str, label: &str, text: &str) -> Markup {
    html! {
        pre.snippet id=(id) aria-label=(label) { code { (text) } }
        (crate::copy_button::button(id))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn line(open: bool) -> ListLine<'static> {
        ListLine {
            id: Some("e1"),
            cells: line_title("cart is undefined", "Checkout"),
            facts: vec![("First seen", html! { "18 December" })],
            actions: html! { a href="/p/p1/errors/e1" { "Open the error" } },
            open,
        }
    }

    /// A native element opens it, and nothing in its summary is another
    /// control.
    #[test]
    fn a_line_opens_in_place_and_its_links_are_inside() {
        let html = list_line(&line(false)).into_string();
        let (summary, more) = html.split_once("</summary>").unwrap();
        assert!(summary.starts_with("<details") && !summary.contains(" open"));
        for control in ["<a ", "<button", "<input"] {
            assert!(!summary.contains(control), "{control}: {summary}");
        }
        assert!(more.contains("First seen") && more.contains("<a "));
        assert!(list_line(&line(true)).into_string().contains(" open"));
    }

    #[test]
    fn a_reader_who_may_not_change_a_setting_gets_no_button() {
        let row = |action| SettingRow {
            label: "Name",
            value: html! { "Shop" },
            note: "",
            action,
        };
        let can = setting_rows(&[row(edit_button("d", "the name"))]).into_string();
        assert!(can.contains(r#"popovertarget="d""#) && can.contains("Edit"));
        let cannot = setting_rows(&[row(html! {})]).into_string();
        assert!(cannot.contains("Shop") && !cannot.contains("srow-act"));
    }

    #[test]
    fn the_choice_in_use_is_said_and_not_only_coloured() {
        let of = |on| Choice {
            label: "New",
            count: Some("33"),
            href: "?show=new&env=staging",
            on,
        };
        let html = pills("People", &[of(true), of(false)]).into_string();
        assert_eq!(html.matches("aria-current=\"true\"").count(), 1);
        let form = segmented_field(
            "Side",
            "side",
            &[("up", "Above"), ("down", "Below")],
            "down",
        )
        .into_string();
        assert!(
            form.contains(r#"value="down" checked"#) && !form.contains(r#"value="up" checked"#)
        );
    }

    /// The button says the choice in use; its menu holds a link per choice.
    #[test]
    fn a_choice_menu_names_the_one_in_use_and_links_them_all() {
        let of = |label, href, on| Choice {
            label,
            count: None,
            href,
            on,
        };
        let all = [
            of("Most people first", "?a", false),
            of("By name", "?b", true),
        ];
        let html = choice_menu("m", "Order", &all).into_string();
        let (button, menu) = html.split_once("</button>").unwrap();
        assert!(button.contains(r#"popovertarget="m""#) && button.contains("By name"));
        assert!(!button.contains("Most people first"));
        assert_eq!(menu.matches("<a ").count(), all.len());
        assert_eq!(menu.matches("aria-current").count(), 1);
    }

    /// A locked switch says why and sends nothing.
    #[test]
    fn a_locked_switch_is_disabled_and_says_why() {
        let row = |locked| SwitchRow {
            name: "email",
            label: "Email",
            note: "",
            on: true,
            locked,
        };
        let html = switch_row(&row(Some("The server sends no email."))).into_string();
        assert!(html.contains(" disabled") && html.contains("The server sends no email."));
        assert!(!switch_row(&row(None)).into_string().contains(" disabled"));
        assert!(html.contains("On") && html.contains("Off"));
    }

    #[test]
    fn a_search_keeps_the_filters() {
        let html = search(&Search {
            action: "/p/p1/audience",
            name: "q",
            label: "Find a person",
            value: "\"><b>",
            kept: &[("env", "staging")],
        })
        .into_string();
        assert!(html.contains(r#"name="env" value="staging""#) && !html.contains("<b>"));
        // It applies as it is typed; without a script, its button is there.
        assert!(html.contains(crate::filters_script::MARK));
        assert!(html.contains(r#"<button class="btn" type="submit">Search</button>"#));
    }
}
