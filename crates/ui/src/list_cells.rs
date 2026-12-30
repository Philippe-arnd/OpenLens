//! What the list pages of UI v4 share: the columns beside the title of a
//! line ([`crate::rows`]), with their names above, and the days a list reads.
//!
//! A column's name is read with each value by a screen reader, and shown
//! beside it on a phone, where the names above are gone.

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

/// A number with its bar, filled to `share` (0 to 1).
pub(crate) fn bar_cell(name: &str, number: &str, share: f64, tone: Tone) -> Markup {
    cell(
        (name, true),
        html! { span.ll-bar { strong.num { (number) } (thin_bar(share, tone)) } },
    )
}

/// The days a page reads and, when they end yesterday, the way to today.
/// `href` is the address of the page with other filters.
pub(crate) fn days_line(
    href: impl Fn(&Filters) -> String,
    f: &Filters,
    period: &PagePeriod,
) -> Markup {
    let today = period.today().map(|d| {
        href(&Filters {
            window: openlens_engine::Window::Range { from: d, to: d },
            ..f.clone()
        })
    });
    html! {
        (crate::days_read(&period.from, &period.to)) "."
        @if let Some(href) = today { " Today is not in it: " a href=(href) { "see today" } "." }
    }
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
