//! Toasts (#1028 B4): a first-party enhancement script under the rule of
//! D-136 (budget D-164), loaded only by the pages that hold a flash message
//! ([`crate::components::flash`]).
//!
//! Progressive enhancement: the server renders the message after a post as
//! an inline banner; the script lifts it into a toast at the bottom of the
//! screen, adds a close button and lets it go after about 5 s, paused while
//! the pointer or the focus is on it. Errors are never flashes: they stay
//! inline, next to what failed.

/// The script, served at [`toast_src`].
pub const TOAST_JS: &str = include_str!("../assets/toast.js");

/// The script's file name under `/assets/toast/`: the start of its
/// SHA-256 and `.js`, cached a year (#579).
pub fn toast_file() -> &'static str {
    static FILE: std::sync::OnceLock<String> = std::sync::OnceLock::new();
    FILE.get_or_init(|| crate::hashed_name(TOAST_JS, "js"))
}

/// Where the pages load the script: `/assets/toast/<hash>.js`.
pub fn toast_src() -> &'static str {
    static SRC: std::sync::OnceLock<String> = std::sync::OnceLock::new();
    SRC.get_or_init(|| format!("/assets/toast/{}", toast_file()))
}

/// The exact `<script>` element a page with a flash message holds.
pub fn toast_tag() -> &'static str {
    static TAG: std::sync::OnceLock<String> = std::sync::OnceLock::new();
    TAG.get_or_init(|| format!("<script src=\"{}\" defer></script>", toast_src()))
}

/// The start of every flash message's element. Escaped text never holds a
/// `<`, so finding it in a rendered body means the page holds one.
pub(crate) const MARK: &str = "<p class=\"notice flash\"";
