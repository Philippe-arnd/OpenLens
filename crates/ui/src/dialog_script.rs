//! The focus handling of the action dialogs (#1028 B2): a first-party
//! enhancement script under the rule of D-136 (budget D-164), loaded only
//! by the pages that hold a [`crate::components::action_dialog`].
//!
//! Progressive enhancement: the dialogs open and close with native
//! `popover` and `<dialog>` alone; the script moves the focus to the first
//! field and back to the button, lets Escape close a dialog the server
//! rendered open after a failed post, and opens the dialog a link's
//! `#id` names (the Ctrl K palette's actions, #1028 B3).

/// The script, served at [`dialog_src`].
pub const DIALOG_JS: &str = include_str!("../assets/dialog.js");

/// The script's file name under `/assets/dialog/`: the start of its
/// SHA-256 and `.js`, cached a year (#579).
pub fn dialog_file() -> &'static str {
    static FILE: std::sync::OnceLock<String> = std::sync::OnceLock::new();
    FILE.get_or_init(|| crate::hashed_name(DIALOG_JS, "js"))
}

/// Where the pages load the script: `/assets/dialog/<hash>.js`.
pub fn dialog_src() -> &'static str {
    static SRC: std::sync::OnceLock<String> = std::sync::OnceLock::new();
    SRC.get_or_init(|| format!("/assets/dialog/{}", dialog_file()))
}

/// The exact `<script>` element a page with an action dialog holds.
pub fn dialog_tag() -> &'static str {
    static TAG: std::sync::OnceLock<String> = std::sync::OnceLock::new();
    TAG.get_or_init(|| format!("<script src=\"{}\" defer></script>", dialog_src()))
}

/// The start of every action dialog's element. Escaped text never holds a
/// `<`, so finding it in a rendered body means the page holds one.
pub(crate) const MARK: &str = "<dialog class=\"action-dialog\"";
