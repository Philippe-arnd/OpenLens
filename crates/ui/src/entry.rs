//! Entry pages (#547): log in, the login link, Welcome and the message
//! page. The sign-in pages have no shell: one `.auth-card` on a plain page,
//! with the brand, a heading, one line of text and the form.

use super::*;
use maud::DOCTYPE;

/// A page outside the shell: one card in the middle of the screen.
pub(crate) fn auth_page(title: &str, body: Markup) -> Markup {
    let p = prefs();
    html! {
        (DOCTYPE)
        html lang="en" data-theme=[p.theme] {
            head {
                meta charset="utf-8";
                meta name="viewport" content="width=device-width, initial-scale=1";
                meta name="color-scheme" content="light dark";
                title { (title) " · OpenLens" }
                link rel="stylesheet" href=(crate::css_href());
                link rel="icon" type="image/svg+xml" href="/assets/favicon.svg";
            }
            body {
                (icons::sprite())
                main.auth {
                    section.card.auth-card aria-labelledby="auth-h" {
                        div.brand { span.blob aria-hidden="true" {} "OpenLens" }
                        (body)
                    }
                    p.auth-foot { "OpenLens " (env!("CARGO_PKG_VERSION")) }
                }
            }
        }
    }
}

/// The admin-token form, the primary action or the way back in (#428).
fn token_form(primary: bool, focus: bool, errors: &FormErrors) -> Markup {
    html! {
        form.auth-form method="post" action="/login" {
            label.field for="token" {
                "Admin token"
                (errors.message("token"))
                input.mono #token name="token" type="password" autocomplete="off" spellcheck="false" required autofocus[focus]
                    aria-invalid=[errors.invalid("token")] aria-describedby=[errors.described_by("token")];
            }
            button.btn.primary[primary] type="submit" { "Open my board" }
        }
    }
}

/// Sign-in page (#591): the admin token first, and the agent's login link
/// as the other way in.
pub fn login(failed: bool, sso: bool, email: bool, password: bool) -> Markup {
    // A failed try (#683): the summary takes the focus. With password
    // sign-in on, it does not say which field (nor which form) was wrong.
    let token_error = FormErrors::field("token", "That token didn't work. Try again?");
    let token = if failed && !password {
        token_error
    } else {
        FormErrors::new()
    };
    auth_page(
        "Sign in",
        html! {
            h1 #auth-h { "Sign in" }
            @if password {
                p { "Sign in with your email and password." }
                @if failed { (FormErrors::form("That didn't work. Check and try again; after a few failed tries, wait 15 minutes.").summary()) }
                form.auth-form method="post" action="/login/password" {
                    label.field for="pw-email" {
                        "Email"
                        input #pw-email name="email" type="email" autocomplete="username" required autofocus[!failed];
                    }
                    label.field for="pw" {
                        "Password"
                        input #pw name="password" type="password" autocomplete="current-password" required;
                    }
                    (crate::password_toggle::toggle("pw"))
                    button.btn.primary type="submit" { "Log in" }
                }
                (crate::password_toggle::script())
                // The way back in, always (#428): a lost password, a locked account.
                details.token-login {
                    summary { "Use the admin token" }
                    (token_form(false, false, &FormErrors::new()))
                }
            } @else {
                p { "Paste the admin token, or open the login link your agent sent you." }
                (token.summary())
                (token_form(true, !failed, &token))
                div.or { "or" }
                p.hint { "Ask your agent for a link: " code { "openlens-cli login-link --email you@…" } }
            }
            @if sso {
                div.or { "or" }
                a.btn href="/oidc/start" { (icon("shield")) "Sign in with your company account" }
            }
            @if email {
                div.or { "or, if you were invited" }
                form.auth-form method="post" action="/login/email" {
                    label.field for="login-email" {
                        "Your email"
                        input #login-email name="email" type="email" autocomplete="email" required;
                    }
                    button.btn type="submit" { "Email me a login link" }
                }
            }
        },
    )
}

/// The page a login link opens: a button that uses the link. A GET never
/// uses it, so a link preview (Slack, Teams, Outlook Safe Links) leaves it
/// valid for the person it was sent to (#315).
pub fn login_continue(action: &str) -> Markup {
    auth_page(
        "Sign in",
        html! {
            h1 #auth-h { "Hello" }
            p { "This link opens your board once. Continue to log in." }
            form.auth-form method="post" action=(action) {
                button.btn.primary type="submit" autofocus { "Continue to my board" }
            }
        },
    )
}

/// First login with the admin token or the agent's link: create your own
/// admin account (named in the team list, and the one SSO signs in to).
/// With password sign-in on, the account gets its password here, so the
/// owner can come back without the token (#775).
///
/// `errors`: the failed submit's errors, keyed by the field ids `email`,
/// `password` and `again` (#683).
pub fn welcome(sso: bool, password: bool, errors: &FormErrors) -> Markup {
    auth_page(
        "Welcome",
        html! {
            h1 #auth-h { "Welcome to OpenLens" }
            p { "You are in with the admin token. Create your own admin account, so the team list knows who you are and you can invite others. Your coding agent's token is made with it: the next page gives you the one block to paste into the agent." }
            (errors.summary())
            form.auth-form method="post" action="/welcome" {
                label.field for="email" {
                    "Your email"
                    (errors.message("email"))
                    input #email name="email" type="email" autocomplete="username" required autofocus[errors.is_empty()] maxlength="200"
                        value=[errors.value("email", None)] aria-invalid=[errors.invalid("email")] aria-describedby=[errors.described_by("email")];
                }
                @if password {
                    label.field for="password" {
                        "Password"
                        (errors.message("password"))
                        input #password name="password" type="password" autocomplete="new-password" required minlength="12" maxlength="200"
                            aria-invalid=[errors.invalid("password")] aria-describedby=[errors.described_by("password")];
                        small { "At least 12 characters; a few words work well." }
                    }
                    label.field for="again" {
                        "Again"
                        (errors.message("again"))
                        input #again name="again" type="password" autocomplete="new-password" required minlength="12" maxlength="200"
                            aria-invalid=[errors.invalid("again")] aria-describedby=[errors.described_by("again")];
                    }
                    (crate::password_toggle::toggle("password again"))
                    (crate::password_toggle::script())
                }
                button.btn.primary type="submit" { "Create my admin account" }
            }
            a.btn.ghost href="/" { "Skip for now" }
            p.small {
                @if password { "Next time, sign in with this email and password. The admin token stays the way back in." }
                @else if sso { "Next time, sign in with your company account." }
                @else { "Next time, use a login link from your agent (" code { "openlens-cli login-link --email you@… --role admin" } ") or the admin token." }
            }
        },
    )
}

/// What `/welcome/account` shows (#860): an invited person's first
/// sign-in.
#[derive(Debug, Default)]
pub struct WelcomeAccount<'a> {
    /// Their email, read-only.
    pub email: &'a str,
    /// Their name from the invitation, prefilled.
    pub name: &'a str,
    /// Password sign-in is on for the instance.
    pub password: bool,
    /// OIDC is on: the company account button.
    pub sso: bool,
    /// Another way back in exists (email links or OIDC), so the step may
    /// be skipped; without one it is required.
    pub skip: bool,
}

/// `/welcome/account`: the invited person creates their sign-in, like the
/// owner's `/welcome`: name, email read-only, password twice (with the
/// show/hide toggle), the company account when OIDC is on.
pub fn welcome_account(v: &WelcomeAccount<'_>, errors: &FormErrors) -> Markup {
    auth_page(
        "Create your sign-in",
        html! {
            h1 #auth-h { "Welcome to OpenLens" }
            p { "You were invited. Create your sign-in now: this link works once, and you come back with it." }
            (errors.summary())
            @if v.password {
                form.auth-form method="post" action="/welcome/account" {
                    label.field for="name" {
                        "Your name"
                        (errors.message("name"))
                        input #name name="name" type="text" autocomplete="name" maxlength="80"
                            value=(errors.value("name", Some(v.name)).unwrap_or_default())
                            aria-invalid=[errors.invalid("name")] aria-describedby=[errors.described_by("name")];
                    }
                    label.field for="email" {
                        "Your email"
                        input #email type="email" autocomplete="username" value=(v.email) readonly;
                    }
                    label.field for="password" {
                        "Password"
                        (errors.message("password"))
                        input #password name="password" type="password" autocomplete="new-password" required minlength="12" maxlength="200" autofocus[errors.is_empty()]
                            aria-invalid=[errors.invalid("password")] aria-describedby=[errors.described_by("password")];
                        small { "At least 12 characters; a few words work well." }
                    }
                    label.field for="again" {
                        "Again"
                        (errors.message("again"))
                        input #again name="again" type="password" autocomplete="new-password" required minlength="12" maxlength="200"
                            aria-invalid=[errors.invalid("again")] aria-describedby=[errors.described_by("again")];
                    }
                    (crate::password_toggle::toggle("password again"))
                    (crate::password_toggle::script())
                    button.btn.primary type="submit" { "Create my sign-in" }
                }
            }
            @if v.sso {
                a.btn href="/oidc/start" { (icon("shield")) "Use your company account" }
            }
            @if !v.password && !v.sso {
                p { "Password sign-in is off on this server: you sign in with a link sent to " b { (v.email) } " from the sign-in page." }
            }
            @if !v.password && !v.sso {
                a.btn href="/" { "Continue" }
            } @else if v.skip {
                a.btn.ghost href="/" { "Skip, I'll sign in with an email link" }
            } @else if v.password {
                p.small { "Required: without a password you could not sign in again once this link is used." }
            }
        },
    )
}

/// The generic empty-state card of a message page (#551): the drawing,
/// the title, the reason, and what follows it.
fn message_card(title: &str, body: Markup, after: Markup) -> Markup {
    html! {
        section.card.empty.message aria-labelledby="message-h" {
            (crate::tables::empty_art())
            div {
                h1 #message-h { (title) }
                p { (body) }
                (after)
            }
        }
    }
}

/// Generic message page (errors, not found, not available).
pub fn message(title: &str, text: &str) -> Markup {
    layout(
        title,
        None,
        message_card(
            title,
            html! { (text) },
            html! { div.actions { a.btn href="/" { "Back to the board" } } },
        ),
    )
}

/// [`message`] with markup (a link back, for instance).
pub fn message_html(title: &str, body: Markup) -> Markup {
    layout(title, None, message_card(title, body, html! {}))
}

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used)]
    use super::*;

    /// The opening tag of the element with this `id`.
    fn tag_of<'a>(html: &'a str, id: &str) -> &'a str {
        let at = html.find(&format!("id=\"{id}\"")).unwrap();
        let start = html[..at].rfind('<').unwrap();
        let end = at + html[at..].find('>').unwrap();
        &html[start..=end]
    }

    fn is_emoji(c: char) -> bool {
        matches!(c as u32, 0x2600..=0x27BF | 0x1F000..=0x1FAFF)
    }

    /// No inline style and no script but the password toggle's (CSP,
    /// D-132), no emoji, no shell.
    fn plain_entry_page(html: &str) {
        let toggle = crate::password_toggle::script().into_string();
        let rest = html.replace(&toggle, "");
        assert!(!html.contains(" style=") && !rest.contains("<script"));
        assert!(!html.chars().any(is_emoji), "no emoji");
        assert!(!html.contains("<aside") && !html.contains("side-nav"));
        assert!(html.contains("auth-card"));
    }

    #[test]
    fn entry_pages_are_one_card_without_the_shell() {
        let all = login(true, true, true, true).into_string();
        let token = login(false, false, false, false).into_string();
        for html in [
            &all,
            &token,
            &login_continue("/l/abc").into_string(),
            &welcome(false, true, &FormErrors::form("nope")).into_string(),
            &welcome(true, false, &FormErrors::new()).into_string(),
            &crate::login_code("ch", true).into_string(),
        ] {
            plain_entry_page(html);
        }
        // The token stays hidden on screen, in both variants.
        for html in [&all, &token] {
            assert!(tag_of(html, "token").contains("type=\"password\""));
        }
        // Every variant shares the one card, separated by "or".
        for action in ["/login\"", "/login/password\"", "/login/email\""] {
            assert!(all.contains(&format!("action=\"{action}")), "{action}");
        }
        assert!(all.contains("href=\"/oidc/start\""));
        assert!(all.matches("class=\"or\"").count() >= 2);
        // The token page offers the agent's login link after an "or" (#591).
        let or = token.find("class=\"or\"").unwrap();
        let hint = token.find("class=\"hint\"").unwrap();
        assert!(or < hint && token[hint..].contains("openlens-cli login-link"));
    }

    /// The welcome page sets the password with the account while password
    /// sign-in is on, and asks for the email only on SSO installs (#775).
    #[test]
    fn welcome_asks_for_a_password_unless_password_sign_in_is_off() {
        let with = welcome(false, true, &FormErrors::new()).into_string();
        assert!(tag_of(&with, "password").contains("type=\"password\""));
        assert!(tag_of(&with, "again").contains("autocomplete=\"new-password\""));
        assert!(with.contains("Skip for now"));
        let sso = welcome(true, false, &FormErrors::new()).into_string();
        assert!(!sso.contains("name=\"password\"") && !sso.contains("name=\"again\""));
        assert!(sso.contains("id=\"email\"") && sso.contains("company account"));
    }

    /// A failed welcome form (#683): the summary takes the focus and links
    /// the field, the field points at its own message, the email typed
    /// comes back, the password never does.
    #[test]
    fn a_failed_welcome_ties_the_error_to_its_field() {
        let errors =
            FormErrors::field("again", "The two passwords differ.").keep("email", "ada-at-example");
        let html = welcome(false, true, &errors).into_string();
        assert_eq!(html.matches("autofocus").count(), 1, "one focus target");
        assert!(tag_of(&html, "error-summary-h").starts_with("<h2"));
        let summary = &html[html.find("error-summary").unwrap()..];
        assert!(summary.contains("href=\"#again\""));
        let again = tag_of(&html, "again");
        assert!(again.contains("aria-invalid=\"true\""));
        assert!(again.contains("aria-describedby=\"again-error\""));
        assert!(html.contains("id=\"again-error\""));
        assert!(!tag_of(&html, "password").contains("aria-invalid"));
        assert!(tag_of(&html, "email").contains("value=\"ada-at-example\""));
        assert!(!tag_of(&html, "again").contains("value="));
        // A first visit focuses the email field and shows no summary.
        let fresh = welcome(false, true, &FormErrors::new()).into_string();
        assert!(!fresh.contains("error-summary"));
        assert!(tag_of(&fresh, "email").contains("autofocus"));
    }

    #[test]
    fn every_brand_outside_the_shell_is_the_morphing_blob() {
        let shared = render_shared(|| message("Gone", "This link expired.")).into_string();
        for html in [
            login(false, false, false, false).into_string(),
            login(true, true, true, true).into_string(),
            login_continue("/l/abc").into_string(),
            welcome(false, true, &FormErrors::new()).into_string(),
            crate::login_code("ch", true).into_string(),
            shared,
        ] {
            assert!(html.contains("class=\"blob\"") && !html.contains("brand-mark"));
        }
    }

    #[test]
    fn the_second_factor_asks_for_a_numeric_one_time_code() {
        let html = crate::login_code("signed", false).into_string();
        let code = tag_of(&html, "totp-code");
        assert!(code.contains("inputmode=\"numeric\""));
        assert!(code.contains("autocomplete=\"one-time-code\""));
        assert!(html.contains("name=\"challenge\" value=\"signed\""));
    }

    #[test]
    fn a_shared_view_says_it_is_read_only() {
        let shared = render_shared(|| message("Gone", "This link expired.")).into_string();
        assert!(shared.contains("class=\"pill") && shared.contains("Read-only view"));
        assert!(
            !shared.contains("<aside")
                && !shared.contains(" style=")
                && !shared.contains("<script")
        );
        let normal = message("Gone", "This link expired.").into_string();
        assert!(!normal.contains("Read-only view"));
    }
}
