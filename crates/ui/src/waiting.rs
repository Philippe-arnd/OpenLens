//! The shell of a page streamed while it is computed: the layout and a
//! waiting panel (the board's, #301 and D-073; the heavy pages', #686).

use crate::*;

/// The page `title` before its content: the layout and a waiting panel
/// saying `doing` and how long it takes, `wait` seconds when known. The
/// content follows the panel in the same `<main>`, and the panel hides
/// itself then (`.board-waiting:not(:last-child)` in `app.css`; no script).
pub fn waiting_shell(title: &str, p: &ProjectInfo<'_>, doing: &str, wait: Option<u64>) -> Markup {
    let wait = match wait {
        Some(s) => format!("This takes about {s} s."),
        None => "This takes a few seconds.".to_owned(),
    };
    layout(
        title,
        Some(p),
        html! {
            div.board-waiting role="status" aria-live="polite" {
                span.spinner aria-hidden="true" {}
                div {
                    strong { (doing) }
                    span.muted { (wait) }
                    span.waiting-bar aria-hidden="true" { span {} }
                }
            }
        },
    )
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
        let s = waiting_shell("Feature flow", &p, "Computing the flow…", None).into_string();
        assert!(s.contains("<title>Feature flow"), "{s}");
        assert!(s.contains("Computing the flow…"), "{s}");
        assert!(s.contains("a few seconds"), "{s}");
        let cut = s.rfind("</main>").unwrap();
        assert!(s[..cut].trim_end().ends_with("</div></div>"), "{s}");
    }
}
