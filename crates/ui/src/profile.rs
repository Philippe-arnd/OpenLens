//! My profile: name and time zone, password, appearance (#215, #428, #438).
//!
//! Moved out of `team.rs` as is (#546).

use super::*;

/// The password card of *My profile* (#428).
pub struct MePassword {
    /// Password sign-in is on.
    pub enabled: bool,
    /// Signed in with the admin token (no account yet).
    pub owner: bool,
    /// This account has a password.
    pub has_password: bool,
    /// The errors of the form just posted on *My profile*, any tab (#683):
    /// field ids `me-name`, `me-tz`, `pw-email`, `pw-current`, `pw-new`,
    /// `pw-again`; the second factor's errors are form errors.
    pub errors: crate::FormErrors,
    /// The second factor (#440).
    pub totp: crate::TotpCard,
}

/// The tabs of *My profile* (#438).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum MeTab {
    /// Name and time zone.
    #[default]
    Profile,
    /// Password.
    SignIn,
    /// Theme and sidebar.
    Appearance,
}

impl MeTab {
    fn title(self) -> &'static str {
        match self {
            Self::Profile => "My profile",
            Self::SignIn => "Sign-in",
            Self::Appearance => "Appearance",
        }
    }
}

/// How the reader wants pages to look (#438).
#[derive(Debug, Clone, Copy, Default)]
pub struct MeLook<'a> {
    /// `light`, `dark`, or `None` to follow the system.
    pub theme: Option<&'a str>,
    /// The sidebar starts folded.
    pub nav_folded: bool,
    /// Saved for the account (across browsers), not only this browser.
    pub per_account: bool,
}

/// My profile: the time zone I read times in, my name (#215, #216), my
/// password (#428) and how pages look (#438), one tab each.
pub fn me(
    tab: MeTab,
    name: Option<&str>,
    email: Option<&str>,
    tz: Option<&str>,
    notice: Option<&str>,
    pw: &MePassword,
    look: &MeLook<'_>,
) -> Markup {
    use crate::components::{ActionDialog, Edit, summary_card};
    let e = &pw.errors;
    // A failed password: its dialog opens (a second factor's error is a
    // form error, its card shows it).
    let pw_failed = ["pw-email", "pw-current", "pw-new", "pw-again"]
        .iter()
        .any(|id| e.error(id).is_some());
    layout(
        tab.title(),
        None,
        html! {
            (crate::components::page_header("My profile",
                html! { @if let Some(e) = email { (e) } @else { "Owner (admin token)" } }, html! {}))
            @if let Some(n) = notice { p.notice role="status" { (n) } }
            // The profile's errors are in its dialog, rendered open.
            @if tab != MeTab::Profile { (pw.errors.summary()) }
            @if tab == MeTab::SignIn && !pw.enabled {
                section.card { p.muted { "Password sign-in is turned off on this server: you sign in with a link or your identity provider." } }
            }
            @if tab == MeTab::SignIn && pw.enabled {
                @if pw.owner {
                    form.card.wide.form-card #password method="post" action="/me/password" aria-labelledby="password-h" {
                        div.section-head { h2 #password-h { (icon("shield")) "Create your admin account" } }
                        p.small { "You signed in with the admin token. Create an account with your email and a password to sign in without it. The token keeps working as the way back in (a lost password, a locked account)." }
                        div.form-grid {
                            label.field.wide { "Email" (e.message("pw-email"))
                                input #pw-email type="email" name="email" autocomplete="username" required maxlength="200"
                                    value=[e.value("pw-email", None)] aria-invalid=[e.invalid("pw-email")] aria-describedby=[e.described_by("pw-email")]; }
                            (new_password(e, "Password"))
                            (crate::password_toggle::toggle("pw-new pw-again"))
                        }
                        (crate::project_settings::form_foot("Create my account", html! { "You then sign in with your email and this password." }))
                    }
                } @else {
                    (summary_card("password", "shield", "Password",
                        &[("Password", html! { @if pw.has_password { "Set" } @else { span.muted { "Not set: you sign in with a link" } } })],
                        Some(&Edit {
                            dialog: ActionDialog {
                                id: "password-edit",
                                icon: "shield",
                                label: if pw.has_password { "Change password" } else { "Set a password" },
                                action: "/me/password",
                                submit: "Save the password",
                                note: html! { "Saving it signs out your other sessions." },
                                open: pw_failed,
                            },
                            fields: html! {
                                input type="email" name="email" value=[email] autocomplete="username" hidden;
                                div.form-grid {
                                    @if pw.has_password {
                                        label.field.wide { "Current password" (e.message("pw-current"))
                                            input #pw-current type="password" name="current" autocomplete="current-password" required maxlength="200"
                                                aria-invalid=[e.invalid("pw-current")] aria-describedby=[e.described_by("pw-current")]; }
                                    }
                                    (new_password(e, "New password"))
                                    (crate::password_toggle::toggle(if pw.has_password { "pw-current pw-new pw-again" } else { "pw-new pw-again" }))
                                }
                            },
                            more: html! {},
                        })))
                }
                (crate::password_toggle::script())
                (crate::totp::totp_card(&pw.totp))
            }
            @if tab == MeTab::Appearance { (appearance(look)) }
            @if tab == MeTab::Profile {
                @let zone = html! { @match tz.filter(|z| !z.is_empty()) { Some(z) => (z), None => span.muted { "Your browser's zone" } } };
                @let name_row = html! { @match name.filter(|n| !n.is_empty()) { Some(n) => (n), None => span.muted { "Not set" } } };
                @let rows: Vec<(&str, Markup)> = if email.is_some() { vec![("Name", name_row), ("Time zone", zone)] } else { vec![("Time zone", zone)] };
                (summary_card("me", "users", "Profile", &rows, Some(&Edit {
                    dialog: ActionDialog {
                        id: "me-edit",
                        icon: "edit",
                        label: "Edit my profile",
                        action: "/me",
                        submit: "Save",
                        note: html! { "Only you see the pages this way." },
                        open: !e.is_empty(),
                    },
                    fields: html! {
                        (e.summary())
                        div.form-grid {
                            @if email.is_some() {
                                label.field { "Name" (e.message("me-name"))
                                    input #me-name type="text" name="name" value=[e.value("me-name", name)] maxlength="80"
                                        aria-invalid=[e.invalid("me-name")] aria-describedby=[e.described_by("me-name")]; }
                            }
                            label.field { "Time zone"
                                (zone_field("timezone", "me-tz", e.value("me-tz", tz).unwrap_or_default(), Some("Your browser's zone"), e))
                                small { "Times and days follow the zone your browser reports. This one counts when it does not (JavaScript off); with neither, UTC." }
                            }
                        }
                    },
                    more: html! {},
                })))
            }
        },
    )
}

/// The new password and its repeat, with their errors (#683). A password
/// is never shown again after a failure.
fn new_password(e: &crate::FormErrors, label: &str) -> Markup {
    html! {
        label.field { (label) (e.message("pw-new"))
            input #pw-new type="password" name="password" autocomplete="new-password" required minlength="12" maxlength="200"
                aria-invalid=[e.invalid("pw-new")] aria-describedby=[e.described_by("pw-new")];
            small { "At least 12 characters; a few words work well." } }
        label.field { "Again" (e.message("pw-again"))
            input #pw-again type="password" name="again" autocomplete="new-password" required minlength="12" maxlength="200"
                aria-invalid=[e.invalid("pw-again")] aria-describedby=[e.described_by("pw-again")]; }
    }
}

/// The theme choice of a look: `light`, `dark`, or `auto` (the system),
/// whatever was stored, so exactly one option is ever checked.
fn theme_choice(look: &MeLook<'_>) -> &'static str {
    match look.theme {
        Some("light") => "light",
        Some("dark") => "dark",
        _ => "auto",
    }
}

/// *Appearance* (#438, #546): the theme and the menu as values; Edit
/// opens the theme as a segmented control with a swatch per option and
/// the folded menu as a switch (v3 B6). The field names and values are
/// the ones `/me/appearance` reads.
fn appearance(look: &MeLook<'_>) -> Markup {
    use crate::components::{ActionDialog, Edit, summary_card};
    let current = theme_choice(look);
    const THEMES: [(&str, &str); 3] = [
        ("light", "Light"),
        ("dark", "Dark"),
        ("auto", "Follow the system"),
    ];
    let theme = THEMES
        .iter()
        .find(|t| t.0 == current)
        .map_or("Follow the system", |t| t.1);
    summary_card(
        "look",
        "sun",
        "Appearance",
        &[
            ("Theme", html! { (theme) }),
            (
                "Menu",
                html! { (if look.nav_folded { "Starts folded: icons only" } else { "Starts open" }) },
            ),
        ],
        Some(&Edit {
            dialog: ActionDialog {
                id: "look-edit",
                icon: "edit",
                label: "Edit the appearance",
                action: "/me/appearance",
                submit: "Save",
                note: html! {
                    @if look.per_account { "Saved with your account: it follows you to every browser you sign in from." }
                    @else { "Saved in this browser (the admin token has no account)." }
                },
                open: false,
            },
            fields: html! {
                fieldset {
                    legend { "Theme" }
                    div.seg.themes {
                        @for (value, label) in THEMES {
                            label {
                                input type="radio" name="theme" value=(value) checked[current == value];
                                span class={ "swatch " (value) } aria-hidden="true" {}
                                (label)
                            }
                        }
                    }
                }
                label.switch {
                    input type="checkbox" role="switch" name="nav_folded" value="on" checked[look.nav_folded];
                    span { b { "Start with the menu folded" } small { "Icons only." } }
                }
            },
            more: html! {},
        }),
    )
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::project_settings::tests::inputs;

    #[test]
    fn the_theme_control_has_exactly_one_checked_option() {
        // Whatever was stored, one option is checked: the stored theme, or
        // the system's for a value the form does not offer.
        for (stored, expect) in [
            (None, "auto"),
            (Some("light"), "light"),
            (Some("dark"), "dark"),
            (Some("sepia"), "auto"),
        ] {
            for nav_folded in [false, true] {
                let look = MeLook {
                    theme: stored,
                    nav_folded,
                    per_account: true,
                };
                let html = appearance(&look).into_string();
                assert!(
                    html.contains(r#"action="/me/appearance""#)
                        && html.contains(r#"method="post""#)
                );
                let radios: Vec<&str> = inputs(&html)
                    .into_iter()
                    .filter(|t| t.contains(r#"type="radio""#))
                    .collect();
                assert!(radios.iter().all(|t| t.contains(r#"name="theme""#)));
                let checked: Vec<&&str> =
                    radios.iter().filter(|t| t.contains(" checked")).collect();
                assert_eq!(checked.len(), 1, "{stored:?}");
                assert!(
                    checked[0].contains(&format!(r#"value="{expect}""#)),
                    "{stored:?}"
                );
                // The folded menu: the same field, as a switch.
                let nav = inputs(&html)
                    .into_iter()
                    .find(|t| t.contains(r#"name="nav_folded""#))
                    .unwrap_or_default();
                assert!(nav.contains(r#"role="switch""#) && nav.contains(r#"value="on""#));
                assert_eq!(nav.contains(" checked"), nav_folded);
                assert!(!html.contains(" style=") && !html.contains("<script"));
            }
        }
    }
}
