//! What the list pages of UI v4 share: the columns beside the title of a
//! line ([`crate::rows`]), with their names above, and the days a list reads.
//!
//! A column's name is read with each value by a screen reader. On a phone,
//! where the names above are gone, it is also shown beside a value that does
//! not say it itself ([`cell`], against [`said_cell`]).

use maud::{Markup, html};
use openlens_engine::{Filters, PagePeriod};

use crate::draw::{Tone, thin_bar};

/// A column beside the title: its name, and whether it needs room for a bar.
pub(crate) type Column<'a> = (&'a str, bool);

/// The names above the lines: the title's, then the others.
pub(crate) fn names(title: &str, columns: &[Column<'_>]) -> Markup {
    html! {
        div.ll-names aria-hidden="true" {
            span { (title) }
            @for (name, wide) in columns { span.wide[*wide] { (name) } }
        }
    }
}

/// The value of a line in the column `c`.
pub(crate) fn cell(c: Column<'_>, value: Markup) -> Markup {
    html! { span.ll-cell.wide[c.1] { span.ll-name { (c.0) ": " } (value) } }
}

/// The same for a value that says what it is: "Too close to call", "31% fast".
pub(crate) fn said_cell(c: Column<'_>, value: Markup) -> Markup {
    html! { span.ll-cell.wide[c.1] { span.sr-only { (c.0) ": " } (value) } }
}

/// A number with its bar, filled to `share` (0 to 1).
pub(crate) fn bar_cell(name: &str, number: &str, share: f64, tone: Tone) -> Markup {
    said_cell(
        (name, true),
        html! { span.ll-bar { strong.num { (number) } (thin_bar(share, tone)) } },
    )
}

/// A line with its switch beside it: a line is itself a button, so nothing to
/// press goes inside. The names above the lines take the same wrap.
pub(crate) fn switched(line: Markup, switch: Markup) -> Markup {
    html! { div.ll-switched { (line) div.ll-switch { (switch) } } }
}

/// The name above the switches.
pub(crate) fn state_name() -> Markup {
    html! { span.muted.small aria-hidden="true" { "State" } }
}

/// A switch that one press sends, with or without a script: it posts `field`
/// as `on` to turn on, and nothing of it to turn off. `kept` holds the other
/// fields of the form.
pub(crate) fn switch_button(
    action: &str,
    field: &str,
    on: bool,
    name: &str,
    kept: Markup,
) -> Markup {
    html! {
        form method="post" action=(action) {
            (kept)
            @if !on { input type="hidden" name=(field) value="on"; }
            button.sw-btn type="submit" role="switch" aria-checked=(on) aria-label=(name) { (if on { "On" } else { "Off" }) }
        }
    }
}

/// The same state for who may not change it.
pub(crate) fn on_off(on: bool) -> Markup {
    html! { span.muted[!on] { (if on { "On" } else { "Off" }) } }
}

/// The days a list reads.
#[derive(Debug, Clone, Default)]
pub struct Days {
    /// The first day (`YYYY-MM-DD`).
    pub from: String,
    /// The last day, included.
    pub to: String,
    /// Today, when they end just before it.
    pub today: Option<chrono::NaiveDate>,
}

impl From<&PagePeriod> for Days {
    fn from(p: &PagePeriod) -> Self {
        Self {
            from: p.from.clone(),
            to: p.to.clone(),
            today: p.today(),
        }
    }
}

/// The days a page reads and, when they end yesterday, the way to today.
/// `href` is the address of the page with other filters.
pub(crate) fn days_line(href: impl Fn(&Filters) -> String, f: &Filters, days: &Days) -> Markup {
    let today = days.today.map(|d| {
        href(&Filters {
            window: openlens_engine::Window::Range { from: d, to: d },
            ..f.clone()
        })
    });
    html! {
        (crate::days_read(&days.from, &days.to)) "."
        @if let Some(href) = today { " " a href=(href) { "See today" } }
    }
}

/// A part of a page folded under its list.
pub(crate) fn fold(title: &str, note: &str, body: Markup, open: bool) -> Markup {
    html! {
        details.card.disclose open[open] {
            summary {
                h2 { (title) }
                @if !note.is_empty() { span.muted.small { (note) } }
                (crate::icon("chev"))
            }
            div.body { (body) }
        }
    }
}

/// The search field above a list: `own` is what the page's address holds
/// beside the filters, all of them sent again.
pub(crate) fn search_box(
    action: &str,
    name: &str,
    label: &str,
    value: &str,
    f: &Filters,
    own: &[(&str, &str)],
) -> Markup {
    let kept = crate::explore::kept_pairs(f, own);
    let kept: Vec<(&str, &str)> = kept.iter().map(|(k, v)| (&**k, &**v)).collect();
    crate::rows::search(&crate::rows::Search {
        action,
        name,
        label,
        value,
        kept: &kept,
    })
}

/// `n` and the word for it: "1 text", "3 texts".
pub(crate) fn count_of(n: i64, one: &str, many: &str) -> String {
    let word = if n == 1 { one } else { many };
    format!("{} {word}", crate::compact(n))
}

/// Several names in a sentence: "A", "A and B", "A, B and C".
pub(crate) fn and_list(names: &[Markup]) -> Markup {
    let last = names.len().saturating_sub(1);
    html! {
        @for (i, name) in names.iter().enumerate() {
            @if i > 0 { @if i == last { " and " } @else { ", " } }
            (name)
        }
    }
}
