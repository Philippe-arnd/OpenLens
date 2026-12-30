//! The shell of a page streamed while it is computed: the layout and a
//! waiting panel (the board's, #301 and D-073; the heavy pages', #686).

use crate::*;

/// The filter bar of a page sent before its content (D-371): drawn from the
/// filters it was asked with, without a query.
pub struct ShellFilters<'a> {
    /// The filters in use.
    pub filters: &'a Filters,
    /// The page's path after `/p/{project}`.
    pub path: &'a str,
    /// Its own query, as raw pairs, kept when a filter changes.
    pub page: &'a [(&'a str, &'a str)],
    /// With the period, as on the board.
    pub with_period: bool,
}

/// The page `title` before its content: the layout and a waiting panel
/// saying `doing` and how long it takes, `wait` seconds when known. The
/// content follows the panel in the same `<main>`, and the panel hides
/// itself then (`.board-waiting:not(:last-child)` in the stylesheet; no script).
/// The lists of the bar hold the value in use alone: `filters.js` completes
/// them from the whole page's bar, which comes with the content (D-371).
pub fn waiting_shell(
    title: &str,
    p: &ProjectInfo<'_>,
    doing: &str,
    wait: Option<u64>,
    bar: &ShellFilters<'_>,
) -> Markup {
    layout_in(
        title,
        Some(p),
        crate::components::context_bar_kept(
            p.id,
            &Board::default(),
            bar.filters,
            bar.path,
            bar.page,
            bar.with_period,
        ),
        panel(doing, wait),
    )
}

/// [`waiting_shell`] of a page without a filter bar.
#[must_use]
pub fn waiting_page(title: &str, p: &ProjectInfo<'_>, doing: &str) -> Markup {
    layout(title, Some(p), panel(doing, None))
}

/// What is being done, and how long it takes: `wait` seconds when known.
fn panel(doing: &str, wait: Option<u64>) -> Markup {
    let wait = match wait {
        Some(s) => format!("This takes about {s} s."),
        None => "This takes a few seconds.".to_owned(),
    };
    html! {
        div.board-waiting role="status" aria-live="polite" {
            span.spinner aria-hidden="true" {}
            div {
                strong { (doing) }
                span.muted { (wait) }
                span.waiting-bar aria-hidden="true" { span {} }
            }
        }
    }
}

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used)]
    use super::*;

    #[test]
    fn a_heavy_page_waits_under_its_own_title_with_the_panel_last_in_main() {
        let p = ProjectInfo {
            id: "p1",
            name: "P",
            key: "k",
        };
        let f = Filters {
            environment: "staging".into(),
            release: Some("1.4.2".into()),
            ..Filters::default()
        };
        let bar = ShellFilters {
            filters: &f,
            path: "/flows",
            page: &[("to", "success")],
            with_period: false,
        };
        let s = waiting_shell("Feature flow", &p, "Computing the flow…", None, &bar).into_string();
        assert!(s.contains("<title>Feature flow"), "{s}");
        assert!(s.contains("Computing the flow…"), "{s}");
        assert!(s.contains("a few seconds"), "{s}");
        let cut = s.rfind("</main>").unwrap();
        assert!(s[..cut].trim_end().ends_with("</div></div>"), "{s}");
        // Its filters are there from the start, and work (D-371).
        let head = &s[..s.find("board-waiting").unwrap()];
        for has in [
            r#"<option value="staging" selected>"#,
            r#"<option value="1.4.2" selected>"#,
            r#"<input type="hidden" name="to" value="success">"#,
            r#"action="/p/p1/flows""#,
        ] {
            assert!(head.contains(has), "{has}: {head}");
        }
        assert!(head.contains(crate::filters_tag()), "{head}");
    }

    #[test]
    fn a_page_without_filters_waits_the_same_way() {
        let p = ProjectInfo {
            id: "p1",
            name: "P",
            key: "k",
        };
        let s = waiting_page("Releases", &p, "Comparing the releases…").into_string();
        assert!(s.contains("<title>Releases"), "{s}");
        let main = &s[s.find("<main").unwrap()..s.rfind("</main>").unwrap()];
        assert!(main.contains("Comparing the releases…"), "{main}");
        assert!(main.trim_end().ends_with("</div></div>"), "{main}");
        assert!(!main.contains("<select"), "{main}");
    }
}
