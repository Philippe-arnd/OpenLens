//! The Team page: the users and the form of one user.

use super::*;

/// One row of the team page (#216).
pub struct UserRow<'a> {
    /// The user.
    pub user: &'a openlens_meta::User,
    /// `active`, `invited`, `expired` or `disabled`.
    pub status: &'a str,
    /// When the pending invitation expires (UTC), if one is open.
    pub expires: Option<String>,
    /// How many API tokens they hold (#807).
    pub tokens: usize,
    /// The most recent use of any of them (RFC 3339), if one was used.
    pub tokens_used: Option<String>,
}

/// The tag tone of a team role.
fn role_tone(role: &str) -> &'static str {
    match role {
        "admin" => "accent",
        "maintainer" => "good",
        _ => "info",
    }
}

/// A team role in words (#844).
fn role_name(role: &str) -> &str {
    if role == "maintainer" {
        "App maintainer"
    } else {
        role
    }
}

/// The tag tone of a team member's status.
fn member_tone(status: &str) -> &'static str {
    match status {
        "active" => "good",
        "disabled" => "bad",
        "expired" => "warn",
        _ => "info",
    }
}

/// The team (#216, #551): the *Invite someone* button and its dialog
/// (#1028 B2), then the people as a
/// table with role and status tags, its search in the table's head.
/// `e`: a failed invite's errors (#683), on the fields `invite-email`,
/// `invite-name`, `invite-role` and `invite-projects`.
pub fn users(
    rows: &[UserRow<'_>],
    projects: &[String],
    new_link: Option<(&str, &str)>,
    q: &str,
    notice: Option<&str>,
    e: &FormErrors,
) -> Markup {
    // A failed invite keeps the role picked (#683).
    let picked = e.value("invite-role", None).unwrap_or("viewer");
    layout(
        "Team",
        None,
        html! {
            div.heading { div {
                h1 { "Team" }
                p.muted { "Admins change everything (settings, alerts, team); App maintainers wire their projects (app address, host rules, feature map, releases, flags, surveys) with their own token; viewers look. The owner (admin token) always has access, so the last admin can't be removed or demoted." }
            } }
            @if let Some(n) = notice { (flash(n)) }
            @if let Some((email, link)) = new_link {
                section.card.wide {
                    h2.mint { (icon("task")) "Login link for " (email) }
                    p { "Send them this one-time link, with: “Open this link to create your sign-in (valid 7 days).” After a password reset it is valid 24 hours." }
                    pre.snippet { code { (link) } }
                }
            }
            (crate::components::action_dialog(
                &crate::components::ActionDialog {
                    id: "invite",
                    icon: "user-plus",
                    label: "Invite someone",
                    action: "/users",
                    submit: "Create the login link",
                    note: html! { "The one-time link shows up at the top of this page, for you to send." },
                    open: !e.is_empty(),
                },
                html! {
                    (e.summary())
                    div.form-grid {
                        label.field { "Email" (e.message("invite-email"))
                            input #invite-email type="email" name="email" required value=[e.value("invite-email", None)]
                                aria-invalid=[e.invalid("invite-email")] aria-describedby=[e.described_by("invite-email")]; }
                        label.field { "Name" (e.message("invite-name"))
                            input #invite-name type="text" name="name" maxlength="80" value=[e.value("invite-name", None)]
                                aria-invalid=[e.invalid("invite-name")] aria-describedby=[e.described_by("invite-name")]; }
                        fieldset.field aria-describedby=[e.described_by("invite-role")] {
                            legend { "Role" }
                            (e.message("invite-role"))
                            div.seg {
                                label { input #invite-role type="radio" name="role" value="viewer" checked[picked == "viewer"] aria-invalid=[e.invalid("invite-role")]; "viewer" }
                                label { input type="radio" name="role" value="maintainer" checked[picked == "maintainer"]; "App maintainer" }
                                label { input type="radio" name="role" value="admin" checked[picked == "admin"]; "admin" }
                            }
                        }
                        label.field { "Projects"
                            (e.message("invite-projects"))
                            input #invite-projects type="text" name="projects" placeholder="all" list="project-ids" value=[e.value("invite-projects", None)]
                                aria-invalid=[e.invalid("invite-projects")] aria-describedby=[e.described_by("invite-projects")];
                            small { "Comma-separated ids (" (projects.join(", ")) "), or empty for all. An App maintainer with none named sees only the apps they create." }
                        }
                    }
                    datalist #project-ids { @for p in projects { option value=(p) {} } }
                },
            ))
            (crate::tables::TableCard {
                label: "People",
                head: html! {
                    h2 { (icon("users")) "People" }
                    form.inline method="get" action="/users" role="search" {
                        label { "Find " input type="text" name="q" value=(q) placeholder="name or email"; }
                        button.ghost type="submit" { "Search" }
                    }
                },
                cols: &[
                    crate::tables::Col::Shown("User"), crate::tables::Col::Shown("Role"),
                    crate::tables::Col::Shown("Projects"), crate::tables::Col::Shown("Status"),
                    crate::tables::Col::Shown("Last sign-in"), crate::tables::Col::Shown("API tokens"),
                    crate::tables::Col::Hidden("Actions"),
                ],
                body: html! {
                    @if rows.is_empty() {
                        tr { td.muted colspan="7" { @if q.is_empty() { "Nobody invited yet." } @else { "Nobody matches." } } }
                    }
                    @for r in rows {
                        @let u = r.user;
                        tr {
                            td { @if let Some(n) = &u.name { strong { (n) } br; } span.small { (u.email) } }
                            td { span class={ "tag tone-" (role_tone(&u.role)) } { (role_name(&u.role)) } }
                            td.small { @match &u.projects { Some(p) if p.is_empty() => span.muted { "none" }, Some(p) => (p.join(", ")), None => span.muted { "all" } } }
                            td.small {
                                span class={ "tag tone-" (member_tone(r.status)) } { (r.status) }
                                @if let Some(e) = &r.expires { br; span.muted { "until " (e) } }
                            }
                            td.small.muted { (u.last_sign_in.as_deref().and_then(|t| t.get(..16)).map(|t| t.replace('T', " ")).unwrap_or_else(|| "never".into())) }
                            td.small.muted {
                                @if r.tokens == 0 { "none" } @else {
                                    (r.tokens) @if r.tokens == 1 { " token" } @else { " tokens" }
                                    br;
                                    (r.tokens_used.as_deref().and_then(|t| t.get(..16)).map(|t| format!("last used {}", t.replace('T', " "))).unwrap_or_else(|| "never used".into()))
                                }
                            }
                            td { a.btn href={ "/users/" (u.id) } { "Edit" } }
                        }
                    }
                },
                foot: html! {},
            }
            .render())
        },
    )
}

/// What removing a member does.
const GONE: &str = "Their account and sign-in links are deleted.";

/// Edit one user: profile, access, sign-in, invitation and removal (#216);
/// `confirm` opens the removal's dialog (#681).
pub fn user_edit(
    u: &openlens_meta::User,
    status: &str,
    projects: &[String],
    confirm: Option<Confirm>,
) -> Markup {
    use crate::detail::{confirm_dialog, confirm_href, danger_item, danger_zone, typed_form};
    let base = format!("/users/{}", u.id);
    let sees_none = u.projects.as_ref().is_some_and(Vec::is_empty);
    layout(
        "Team",
        None,
        html! {
            div.heading { div {
                h1 { (u.name.as_deref().unwrap_or(&u.email)) }
                p.muted { a href="/users" { "← Team" } " · " (status) }
            } }
            section.card.wide {
                h2.violet { (icon("users")) "Profile and access" }
                form.settings method="post" action=(base) {
                    label { "Name " input type="text" name="name" value=[u.name.as_deref()] maxlength="80"; }
                    label { "Email " input type="email" name="email" value=(u.email) required maxlength="200"; }
                    label { "Role " select name="role" {
                        option value="viewer" selected[u.role == "viewer"] { "viewer" }
                        option value="maintainer" selected[u.role == "maintainer"] { "App maintainer" }
                        option value="admin" selected[u.role == "admin"] { "admin" }
                    } }
                    label { "Projects " input type="text" name="projects" value=(u.projects.as_ref().map(|p| p.join(",")).unwrap_or_default()) placeholder=(if sees_none { "none" } else { "all" }) list="project-ids"; }
                    datalist #project-ids { @for p in projects { option value=(p) {} } }
                    button type="submit" { "Save" }
                }
                @if sees_none {
                    p.muted.small {
                        "They see no project now. Name the projects they may see"
                        // An App maintainer has a list, never all of them.
                        @if u.role != "maintainer" { ", or type " code { "*" } " for every project" }
                        "."
                    }
                }
                p.muted.small { "Changing the email keeps the user's sessions and history." }
            }
            section.card.wide {
                h2.sky { (icon("shield")) "Sign-in" }
                div.actions {
                    form.inline method="post" action={ (base) "/link" } { button type="submit" { (if status == "invited" || status == "expired" { "Resend the invitation" } else { "New login link" }) } }
                    @if !u.disabled && status != "invited" {
                        form.inline method="post" action={ (base) "/reset-password" } { button.ghost type="submit" { "Reset the password" } }
                    }
                    @if status == "invited" {
                        a.btn.ghost href=(confirm_href(&base, Confirm::Revoke)) { "Revoke the invitation…" }
                    }
                    @if u.disabled {
                        form.inline method="post" action={ (base) "/enable" } { button type="submit" { "Enable sign-in" } }
                    } @else {
                        form.inline method="post" action={ (base) "/disable" } { button.ghost type="submit" { "Disable sign-in" } }
                    }
                    @if u.oidc_sub.is_some() {
                        form.inline method="post" action={ (base) "/unlink" } { button.ghost type="submit" { "Unlink single sign-on" } }
                    }
                }
                p.muted.small { "Disabling ends their sessions at once and keeps the account; enabling lets them sign in again. Resetting the password ends their sessions and gives you a one-time link (24 h) for them to set a new one; no password is ever shown." }
                @if let Some(at) = &u.oidc_iss {
                    p.muted.small { "Linked to one account at " (at) ". Unlinking ends their sessions; the next single sign-on with this email links the account it comes from." }
                }
            }
            (danger_zone("user-danger", "Remove", danger_item("Remove from the team",
                html! { (GONE) },
                html! { a.btn.danger-btn href=(confirm_href(&base, Confirm::Delete)) { "Remove…" } })))
            @if confirm == Some(Confirm::Delete) {
                (confirm_dialog(&format!("Remove {} from the team?", u.email), html! { (GONE) },
                    typed_form(&format!("{base}/delete"), &u.email, "Remove from the team", &base)))
            }
            @if confirm == Some(Confirm::Revoke) && status == "invited" {
                (crate::detail::word_dialog(&format!("Revoke the invitation of {}?", u.email),
                    html! { "Their invitation link stops working. Resend the invitation to let them in later." },
                    &format!("{base}/revoke"), Confirm::Revoke, "Revoke the invitation", &base))
            }
        },
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    fn member(role: &str, projects: Option<Vec<String>>) -> String {
        let u = openlens_meta::User {
            id: "u_1".into(),
            email: "vic".into(),
            role: role.into(),
            projects,
            created_at: "2026-12-01T00:00:00Z".into(),
            name: None,
            timezone: None,
            disabled: false,
            last_sign_in: None,
            oidc_iss: None,
            oidc_sub: None,
        };
        user_edit(&u, "active", &["shop".to_owned()], None).into_string()
    }

    /// The page advises only what the server accepts: an App maintainer is
    /// never given every project (D-273).
    #[test]
    fn a_member_who_sees_no_project_is_told_what_their_role_accepts() {
        let every = "for every project";
        let none = r#"name="projects" value="" placeholder="none""#;
        for (role, star) in [("viewer", true), ("admin", true), ("maintainer", false)] {
            let html = member(role, Some(Vec::new()));
            assert!(html.contains("They see no project now"), "{role}: {html}");
            assert_eq!(html.contains(every), star, "{role}: {html}");
            assert!(html.contains(none), "{role}: {html}");
        }
        // No list at all is every project, and a list shows itself.
        let html = member("viewer", None);
        assert!(html.contains(r#"value="" placeholder="all""#), "{html}");
        assert!(!html.contains("They see no project now"), "{html}");
        let html = member("maintainer", Some(vec!["shop".to_owned()]));
        assert!(html.contains(r#"name="projects" value="shop""#), "{html}");
    }
}
