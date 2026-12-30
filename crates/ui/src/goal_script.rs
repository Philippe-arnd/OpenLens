//! The script of the dialog that sets a goal (#1338): a first-party
//! enhancement script under the rule of D-136 (budget D-164), loaded only
//! by the pages that hold that dialog.
//!
//! Progressive enhancement: the dialog opens by a link and its form posts
//! without it. The script opens it over the page, shows the − and +, follows
//! the measure picked, keeps the focus inside, and says at once how the
//! value stands against the target, by the rule of
//! [`openlens_engine::goals::standing`]. Both pass the same cases
//! (`goals/cases.json`; `sdk/js/test/goal-reading.test.ts`).

/// The script, served at [`goal_src`].
pub const GOAL_JS: &str = include_str!("../assets/goal.js");

/// The script's file name under `/assets/goal/`: the start of its SHA-256
/// and `.js`, cached a year (#579).
pub fn goal_file() -> &'static str {
    static FILE: std::sync::OnceLock<String> = std::sync::OnceLock::new();
    FILE.get_or_init(|| crate::hashed_name(GOAL_JS, "js"))
}

/// Where the pages load the script: `/assets/goal/<hash>.js`.
pub fn goal_src() -> &'static str {
    static SRC: std::sync::OnceLock<String> = std::sync::OnceLock::new();
    SRC.get_or_init(|| format!("/assets/goal/{}", goal_file()))
}

/// The exact `<script>` element a page with the dialog holds.
pub fn goal_tag() -> &'static str {
    static TAG: std::sync::OnceLock<String> = std::sync::OnceLock::new();
    TAG.get_or_init(|| format!("<script src=\"{}\" defer></script>", goal_src()))
}

/// The dialog's element. Escaped text never holds a `<`.
pub(crate) const MARK: &str = "<dialog class=\"action-dialog\" id=\"set-goal\"";
