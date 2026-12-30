//! The info bubbles on hover (#1304): a first-party enhancement script
//! under the rule of D-136 (budget D-164), loaded only by the pages that
//! hold a [`crate::glossary::bubble`].
//!
//! Progressive enhancement: a bubble opens by a click, a tap or Enter and
//! closes by Escape with the native `popover` alone. The script opens it
//! when a mouse rests on its button, keeps it while the mouse is on it, and
//! keeps it for good after a click. It never opens one over a menu or a
//! dialog that is already open, unless the button is inside it.

/// The script, served at [`info_src`].
pub const INFO_JS: &str = include_str!("../assets/info.js");

/// The script's file name under `/assets/info/`: the start of its SHA-256
/// and `.js`, cached a year (#579).
pub fn info_file() -> &'static str {
    static FILE: std::sync::OnceLock<String> = std::sync::OnceLock::new();
    FILE.get_or_init(|| crate::hashed_name(INFO_JS, "js"))
}

/// Where the pages load the script: `/assets/info/<hash>.js`.
pub fn info_src() -> &'static str {
    static SRC: std::sync::OnceLock<String> = std::sync::OnceLock::new();
    SRC.get_or_init(|| format!("/assets/info/{}", info_file()))
}

/// The exact `<script>` element a page with a bubble holds.
pub fn info_tag() -> &'static str {
    static TAG: std::sync::OnceLock<String> = std::sync::OnceLock::new();
    TAG.get_or_init(|| format!("<script src=\"{}\" defer></script>", info_src()))
}

/// Whether a page needs the script: it holds a bubble, or it is a shell
/// sent before its content (D-073), which may bring some. Escaped text
/// never holds a `<`.
pub(crate) fn needed(body: &str) -> bool {
    [
        "<button class=\"kpi-info\"",
        "<div class=\"board-waiting\"",
        "<div class=\"list-waiting\"",
    ]
    .iter()
    .any(|x| body.contains(x))
}

#[cfg(test)]
mod tests {
    use maud::html;

    /// Only the pages with a bubble, or whose content comes later, load it.
    #[test]
    fn a_page_loads_the_script_when_it_may_hold_a_bubble() {
        let page = |body| crate::layout("Not found", None, body).into_string();
        assert!(page(crate::glossary::info("Stickiness")).contains(super::info_tag()));
        assert!(page(html! { div.board-waiting {} }).contains(super::info_tag()));
        assert!(!page(html! { p { "ⓘ" } }).contains(super::info_tag()));
    }
}
