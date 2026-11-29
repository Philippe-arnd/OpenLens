//! Show or hide a password field (#827, D-132): the one script the
//! dashboard pages may load besides the replay player (D-011), and only on
//! the pages that hold a password field.
//!
//! Progressive enhancement: [`toggle`] renders its button `hidden`, and the
//! script reveals it. Without the script, the form works as before.

use maud::{Markup, PreEscaped, html};

/// The script, served at [`password_toggle_src`].
pub const PASSWORD_TOGGLE_JS: &str = include_str!("../assets/password-toggle.js");

/// The script's file name under `/assets/password-toggle/`: the start of
/// its SHA-256 and `.js`, so the browser may keep it for a year (#579).
pub fn password_toggle_file() -> &'static str {
    static FILE: std::sync::OnceLock<String> = std::sync::OnceLock::new();
    FILE.get_or_init(|| crate::hashed_name(PASSWORD_TOGGLE_JS, "js"))
}

/// Where the pages load the script: `/assets/password-toggle/<hash>.js`.
pub fn password_toggle_src() -> &'static str {
    static SRC: std::sync::OnceLock<String> = std::sync::OnceLock::new();
    SRC.get_or_init(|| format!("/assets/password-toggle/{}", password_toggle_file()))
}

/// The exact `<script>` element a password page holds. The server allows
/// `script-src 'self'` on a page only when it holds this element; escaped
/// text can never produce it.
pub fn password_toggle_tag() -> &'static str {
    static TAG: std::sync::OnceLock<String> = std::sync::OnceLock::new();
    TAG.get_or_init(|| format!("<script src=\"{}\" defer></script>", password_toggle_src()))
}

/// The script element, once per page that holds a [`toggle`].
pub(crate) fn script() -> Markup {
    PreEscaped(password_toggle_tag().to_owned())
}

/// The show/hide button for the password fields `ids` (one button for a
/// password and its repeat). A sibling of the fields' labels, never inside
/// one: its own text is its accessible name.
pub(crate) fn toggle(ids: &str) -> Markup {
    html! {
        button.ghost.pw-toggle type="button" hidden aria-pressed="false" aria-controls=(ids) { "Show password" }
    }
}

#[cfg(test)]
mod tests {
    use crate::{FormErrors, MePassword, MeTab, TotpCard};

    fn toggles(page: &str) -> usize {
        page.matches(super::password_toggle_tag()).count()
    }

    #[test]
    fn the_button_is_hidden_until_the_script_shows_it() {
        let page = crate::welcome(false, true, &FormErrors::new()).into_string();
        let start = page.find(r#"<button class="ghost pw-toggle""#).unwrap_or(0);
        let button = &page[start..];
        let button = &button[..button.find("</button>").unwrap_or(0)];
        for part in [
            r#" type="button""#,
            " hidden",
            r#" aria-pressed="false""#,
            r#" aria-controls="password again""#,
            ">Show password",
        ] {
            assert!(button.contains(part), "{part} missing in {button}");
        }
        assert_eq!(toggles(&page), 1);
    }

    #[test]
    fn the_script_loads_only_on_pages_with_a_password_field() {
        let welcome = |pw| crate::welcome(false, pw, &FormErrors::new()).into_string();
        assert_eq!(toggles(&welcome(true)), 1);
        assert_eq!(toggles(&welcome(false)), 0);
        assert!(!welcome(false).contains("pw-toggle"));

        let login = |pw| crate::login(false, false, false, pw).into_string();
        let with = login(true);
        assert_eq!(toggles(&with), 1);
        assert!(with.contains(r#"aria-controls="pw""#));
        assert_eq!(toggles(&login(false)), 0);

        let me = |tab, enabled, owner| {
            let pw = MePassword {
                enabled,
                owner,
                has_password: true,
                errors: FormErrors::new(),
                totp: TotpCard::default(),
            };
            crate::me(tab, None, Some("ana"), None, None, &pw, &Default::default()).into_string()
        };
        let change = me(MeTab::SignIn, true, false);
        assert_eq!(toggles(&change), 1);
        assert!(change.contains(r#"aria-controls="pw-current pw-new pw-again""#));
        let create = me(MeTab::SignIn, true, true);
        assert_eq!(toggles(&create), 1);
        assert!(create.contains(r#"aria-controls="pw-new pw-again""#));
        assert_eq!(toggles(&me(MeTab::SignIn, false, false)), 0);
        assert_eq!(toggles(&me(MeTab::Profile, true, false)), 0);
    }

    #[test]
    fn the_script_has_no_inline_code_nor_eval() {
        let js = super::PASSWORD_TOGGLE_JS;
        assert!(!js.contains("eval(") && !js.contains("Function(") && !js.contains("innerHTML"));
        assert!(super::password_toggle_file().ends_with(".js"));
    }
}
