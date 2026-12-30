//! The Ctrl K / ⌘K palette (#1028 B3): a first-party enhancement script
//! under the rule of D-136 (budget D-164), loaded by every page that holds
//! the palette ([`crate::goto::palette`], the pages of a project).
//!
//! Progressive enhancement: the palette is a native popover holding the
//! Go to… form and a list of links the server rendered (the pages, and
//! the actions that open a page with its dialog). The phone's Search
//! button opens it without any script. The script adds the shortcut,
//! filtering as you type and the arrow keys; it renders no data.

/// The script, served at [`palette_src`].
pub const PALETTE_JS: &str = include_str!("../assets/palette.js");

/// The script's file name under `/assets/palette/`: the start of its
/// SHA-256 and `.js`, cached a year (#579).
pub fn palette_file() -> &'static str {
    static FILE: std::sync::OnceLock<String> = std::sync::OnceLock::new();
    FILE.get_or_init(|| crate::hashed_name(PALETTE_JS, "js"))
}

/// Where the pages load the script: `/assets/palette/<hash>.js`.
pub fn palette_src() -> &'static str {
    static SRC: std::sync::OnceLock<String> = std::sync::OnceLock::new();
    SRC.get_or_init(|| format!("/assets/palette/{}", palette_file()))
}

/// The exact `<script>` element a page with the palette holds.
pub fn palette_tag() -> &'static str {
    static TAG: std::sync::OnceLock<String> = std::sync::OnceLock::new();
    TAG.get_or_init(|| format!("<script src=\"{}\" defer></script>", palette_src()))
}

/// `page` without the `<script>` elements the shell adds to any page that
/// holds what they enhance: the palette's, the self-applying filters', the
/// toasts' (#1028 B4) and the info bubbles' (#1304). The tests that check a page runs no other
/// script (D-136) look at the rest.
#[cfg(test)]
pub(crate) fn without_palette(page: &str) -> String {
    page.replace(palette_tag(), "")
        .replace(crate::filters_tag(), "")
        .replace(crate::toast_tag(), "")
        .replace(crate::info_tag(), "")
}
