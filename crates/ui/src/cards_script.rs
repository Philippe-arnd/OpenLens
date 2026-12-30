//! The script of the cards of Next actions (#1329): a first-party
//! enhancement script under the rule of D-136 (budget D-164), loaded only by
//! the pages that hold such a card.
//!
//! Progressive enhancement: the links of a card show the previous and the
//! next one without it. The script follows them on a swipe, on a drag with the
//! mouse, and on the left and right arrows when the card has the focus. It
//! never decides.

/// The script, served at [`cards_src`].
pub const CARDS_JS: &str = include_str!("../assets/cards.js");

/// The script's file name under `/assets/cards/`: the start of its SHA-256
/// and `.js`, cached a year (#579).
pub fn cards_file() -> &'static str {
    static FILE: std::sync::OnceLock<String> = std::sync::OnceLock::new();
    FILE.get_or_init(|| crate::hashed_name(CARDS_JS, "js"))
}

/// Where the pages load the script: `/assets/cards/<hash>.js`.
pub fn cards_src() -> &'static str {
    static SRC: std::sync::OnceLock<String> = std::sync::OnceLock::new();
    SRC.get_or_init(|| format!("/assets/cards/{}", cards_file()))
}

/// The exact `<script>` element a page with cards holds.
pub fn cards_tag() -> &'static str {
    static TAG: std::sync::OnceLock<String> = std::sync::OnceLock::new();
    TAG.get_or_init(|| format!("<script src=\"{}\" defer></script>", cards_src()))
}

/// The element of the cards. Escaped text never holds a `<`.
pub(crate) const MARK: &str = "<div class=\"ncards\"";
