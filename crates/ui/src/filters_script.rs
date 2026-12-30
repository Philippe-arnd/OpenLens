//! Filters that apply themselves (#1028 B4): a first-party enhancement
//! script under the rule of D-136 (budget D-164), loaded only by the pages
//! that hold a filter form marked `data-autosubmit`.
//!
//! Progressive enhancement: every filter form is a plain GET form with its
//! Apply button. The script submits it when a select, a radio or a checkbox
//! is picked, and soon after the last key in a text or a number (D-450); it
//! hides Apply, except beside a date, a whole name (`data-enter`) or, on a
//! touch screen, any text: these wait for Enter. The page opens by GET, and
//! the field gets its focus and its caret back. A change of a select made with arrow
//! keys never submits (WCAG 3.2.2): it reveals Apply, and a select submits
//! on Enter or when it loses focus with a new value.

/// The script, served at [`filters_src`].
pub const FILTERS_JS: &str = include_str!("../assets/filters.js");

/// The script's file name under `/assets/filters/`: the start of its
/// SHA-256 and `.js`, cached a year (#579).
pub fn filters_file() -> &'static str {
    static FILE: std::sync::OnceLock<String> = std::sync::OnceLock::new();
    FILE.get_or_init(|| crate::hashed_name(FILTERS_JS, "js"))
}

/// Where the pages load the script: `/assets/filters/<hash>.js`.
pub fn filters_src() -> &'static str {
    static SRC: std::sync::OnceLock<String> = std::sync::OnceLock::new();
    SRC.get_or_init(|| format!("/assets/filters/{}", filters_file()))
}

/// The exact `<script>` element a page with a self-applying filter holds.
pub fn filters_tag() -> &'static str {
    static TAG: std::sync::OnceLock<String> = std::sync::OnceLock::new();
    TAG.get_or_init(|| format!("<script src=\"{}\" defer></script>", filters_src()))
}

/// The attribute that marks a filter form. Escaped text never holds a
/// `<`, so the attribute (with its leading space and the next character)
/// only matches inside a tag.
pub(crate) const MARK: &str = " data-autosubmit";
