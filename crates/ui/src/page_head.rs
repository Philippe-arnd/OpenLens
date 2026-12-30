//! The head of a page (#1298): its title, an ⓘ with the long explanation, one
//! muted line of facts, and what can be done on the right. A settings page has
//! the same one, with at most one main button; its tabs are the shell's. Then
//! the parts of a line of facts: the days read, and how much a list shows.

use chrono::{Datelike, NaiveDate};
use maud::{Markup, html};

/// What the head of a page holds.
pub struct PageHead<'a> {
    /// The title, the page's only `h1`.
    pub title: &'a str,
    /// What the page is about, in a few sentences: behind the ⓘ.
    pub about: Option<Markup>,
    /// The facts, on one line: the days read, how many. May be empty.
    pub line: Markup,
    /// One main button at most, then a menu. May be empty.
    pub actions: Markup,
}

/// The head of a page.
#[must_use]
pub fn page_head(h: &PageHead<'_>) -> Markup {
    html! {
        div.heading {
            div {
                @if let Some(about) = &h.about {
                    div.title-row {
                        h1 { (h.title) }
                        (crate::glossary::bubble("page-about", "this page", about.clone()))
                    }
                } @else {
                    h1 { (h.title) }
                }
                @if !h.line.0.is_empty() { p.muted { (h.line) } }
            }
            @if !h.actions.0.is_empty() { div.actions { (h.actions) } }
        }
    }
}

/// The head of every page of the administration; its tabs are the shell's.
/// `about` is what this tab is about, `line` its one fact, and `action` its
/// main button; may be empty.
pub(crate) fn admin_head(about: Markup, line: Markup, action: Markup) -> Markup {
    page_head(&PageHead {
        title: "Administration",
        about: Some(html! {
            (about) " This page is for the whole OpenLens server, every project. Only admins see it."
        }),
        line,
        actions: action,
    })
}

/// One plain sentence above a list, saying what it holds or what stands out.
#[must_use]
pub fn list_sentence(text: Markup) -> Markup {
    html! { p.list-sentence { (text) } }
}

/// How much of a list is shown: "7 of 24 routes, 1 to 28 December".
#[must_use]
pub fn shown_of(shown: usize, total: usize, what: &str, days: &str) -> String {
    let count = if shown == total {
        format!("{total} {what}")
    } else {
        format!("{shown} of {total} {what}")
    };
    if days.is_empty() {
        count
    } else {
        format!("{count}, {days}")
    }
}

/// The days from `from` to `to` (`YYYY-MM-DD`, both included) as people say
/// them: "1 to 28 December". The year shows when it is not this one.
#[must_use]
pub fn days_read(from: &str, to: &str) -> String {
    days_in(from, to, chrono::Utc::now().year())
}

fn days_in(from: &str, to: &str, this_year: i32) -> String {
    let (Ok(a), Ok(b)) = (from.parse::<NaiveDate>(), to.parse::<NaiveDate>()) else {
        return format!("{from} to {to}");
    };
    let end = if b.year() == this_year && a.year() == b.year() {
        "%-d %B"
    } else {
        "%-d %B %Y"
    };
    let start = if a.year() != b.year() {
        "%-d %B %Y"
    } else if a.month() != b.month() {
        "%-d %B"
    } else {
        "%-d"
    };
    if a == b {
        b.format(end).to_string()
    } else {
        format!("{} to {}", a.format(start), b.format(end))
    }
}

/// A moment as people say it, in the zone `tz`: "6 December, 10:30". The year
/// shows when it is not this one. `t` is in seconds since 1970.
#[must_use]
pub fn moment(t: i64, tz: &str) -> String {
    let zone: chrono_tz::Tz = tz.parse().unwrap_or(chrono_tz::UTC);
    let this_year = chrono::Utc::now().with_timezone(&zone).year();
    moment_in(t, zone, this_year)
}

fn moment_in(t: i64, zone: chrono_tz::Tz, this_year: i32) -> String {
    let Some(at) = chrono::DateTime::from_timestamp(t, 0) else {
        return String::new();
    };
    let at = at.with_timezone(&zone);
    let words = if at.year() == this_year {
        "%-d %B, %H:%M"
    } else {
        "%-d %B %Y, %H:%M"
    };
    at.format(words).to_string()
}

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used)]
    use super::*;

    #[test]
    fn days_are_said_as_people_say_them() {
        for (from, to, said) in [
            ("2026-12-01", "2026-12-28", "1 to 28 December"),
            ("2026-11-30", "2026-12-27", "30 November to 27 December"),
            ("2026-12-29", "2026-12-29", "29 December"),
            (
                "2025-12-20",
                "2026-01-16",
                "20 December 2025 to 16 January 2026",
            ),
            ("2025-03-01", "2025-03-28", "1 to 28 March 2025"),
            ("2025-03-01", "2025-03-01", "1 March 2025"),
            ("soon", "2025-03-01", "soon to 2025-03-01"),
        ] {
            assert_eq!(days_in(from, to, 2026), said);
        }
    }

    /// On the clock of the reader, on the last night of a year too.
    #[test]
    fn a_moment_is_said_as_people_say_it() {
        let t = "2026-12-31T23:30:00Z".parse::<chrono::DateTime<chrono::Utc>>();
        let t = t.unwrap().timestamp();
        let utc = chrono_tz::UTC;
        assert_eq!(moment_in(t, utc, 2026), "31 December, 23:30");
        assert_eq!(moment_in(t, utc, 2027), "31 December 2026, 23:30");
        let paris = chrono_tz::Europe::Paris;
        assert_eq!(moment_in(t, paris, 2027), "1 January, 00:30");
    }

    #[test]
    fn a_list_says_how_much_of_it_shows() {
        let days = "1 to 28 December";
        assert_eq!(
            shown_of(7, 24, "routes", days),
            "7 of 24 routes, 1 to 28 December"
        );
        assert_eq!(shown_of(24, 24, "routes", ""), "24 routes");
    }

    /// The long explanation is behind an ⓘ beside the title; a head without
    /// one is only its title, and nothing empty is rendered.
    #[test]
    fn a_head_explains_itself_behind_a_button() {
        let head = |about| {
            page_head(&PageHead {
                title: "Errors",
                about,
                line: html! { "1 to 28 December." },
                actions: html! {},
            })
            .into_string()
        };
        let html = head(Some(html! { "What broke." }));
        assert!(html.contains("<h1>Errors</h1><button"), "{html}");
        assert!(html.contains(r#"popovertarget="page-about""#), "{html}");
        assert!(html.contains("What broke."), "{html}");
        assert!(html.contains(r#"<p class="muted">1 to 28 December.</p>"#));
        let plain = head(None);
        assert!(!plain.contains("<button") && !plain.contains("actions"));
    }
}
