//! The Team page (#1424): the people with what each may do, the dialog that
//! invites someone, and the page of one person.

use chrono::{DateTime, Utc};

use super::*;
use crate::components::{ActionDialog, dialog_box, main_button};
use crate::rows::{SettingRow, setting_rows};
use crate::setting_line::{card_head, columns};

/// One row of the team page (#216).
pub struct UserRow<'a> {
    /// The user.
    pub user: &'a openlens_meta::User,
    /// `active`, `invited`, `expired` or `disabled`.
    pub status: &'a str,
    /// When the pending invitation ends, if one is open.
    pub expires: Option<DateTime<Utc>>,
    /// How many API tokens they hold (#807).
    pub tokens: usize,
    /// The most recent use of any of them (RFC 3339), if one was used.
    pub tokens_used: Option<String>,
}

/// A one-time link just made, shown on this one page.
pub struct NewLink<'a> {
    /// Whom it is for.
    pub email: &'a str,
    /// The link.
    pub link: &'a str,
    /// How long it works.
    pub hours: i64,
}

/// What the Team page shows.
pub struct TeamView<'a> {
    /// The people, those that match `q`.
    pub rows: &'a [UserRow<'a>],
    /// Every project: its id and its name.
    pub projects: &'a [(String, String)],
    /// A link just made.
    pub link: Option<NewLink<'a>>,
    /// The search.
    pub q: &'a str,
    /// What was just done.
    pub notice: Option<&'a str>,
    /// A refused invitation, with what was typed (#683).
    pub errors: &'a FormErrors,
    /// The reader's time zone.
    pub tz: &'a str,
}

/// The three roles: the value, the name, and what it may do. Alerts stay with
/// the admins.
const ROLES: [(&str, &str, &str); 3] = [
    ("viewer", "Viewer", "Reads the projects you choose"),
    (
        "maintainer",
        "Maintainer",
        "Also connects apps: address, features, releases, flags and surveys",
    ),
    (
        "admin",
        "Admin",
        "Changes everything: team, alerts, settings",
    ),
];

/// A team role in words (#844).
fn role_name(role: &str) -> &str {
    ROLES
        .iter()
        .find(|(value, ..)| *value == role)
        .map_or(role, |(_, name, _)| name)
}

/// People on the page before it needs a search.
const ONE_SCREEN: usize = 20;

/// A stored time (RFC 3339) in the words of a list; as it came when it cannot
/// be read.
fn said(at: &str, tz: &str) -> String {
    match DateTime::parse_from_rfc3339(at) {
        Ok(t) => crate::replay_story::when(t.with_timezone(&Utc), tz),
        Err(_) => local_time(at, tz, false),
    }
}

/// What stands out of a person's sign-in; nothing for someone who signs in.
fn standing(status: &str, expires: Option<DateTime<Utc>>, tz: &str) -> Option<String> {
    match (status, expires) {
        ("invited", Some(t)) => Some(format!(
            "Invited. The link works until {}",
            crate::replay_story::when(t, tz)
        )),
        ("invited", None) => Some("Invited".to_owned()),
        ("expired", _) => Some("The invitation has ended".to_owned()),
        ("disabled", _) => Some("Disabled: cannot sign in".to_owned()),
        _ => None,
    }
}

/// The projects a person sees, by their names.
fn sees(u: &openlens_meta::User, projects: &[(String, String)]) -> String {
    match &u.projects {
        None => "All projects".to_owned(),
        Some(p) if p.is_empty() => "None yet".to_owned(),
        Some(p) => p
            .iter()
            .map(|id| {
                let named = projects.iter().find(|(i, _)| i == id);
                named.map_or(id.as_str(), |(_, name)| name)
            })
            .collect::<Vec<_>>()
            .join(", "),
    }
}

/// The email, the name, the role and the projects of a person, new or not.
/// The ids are `<of>-email` and so on; `er` keeps what was typed (#683).
struct Fields<'a> {
    of: &'a str,
    er: &'a FormErrors,
    /// The person as stored; none for an invitation.
    now: Option<&'a openlens_meta::User>,
    projects: &'a [(String, String)],
}

impl Fields<'_> {
    fn text(&self, name: &str, label: &str, kind: &str, stored: Option<&str>) -> Markup {
        let id = format!("{}-{name}", self.of);
        let er = self.er;
        let max = if name == "name" { "80" } else { "200" };
        html! {
            label.field { (label) (er.message(&id))
                input id=(id) type=(kind) name=(name) required[name == "email"] maxlength=(max) value=[er.value(&id, stored)]
                    aria-invalid=[er.invalid(&id)] aria-describedby=[er.described_by(&id)]; }
        }
    }

    fn all(&self) -> Markup {
        let (of, er, now) = (self.of, self.er, self.now);
        let (role_id, projects_id) = (format!("{of}-role"), format!("{of}-projects"));
        let role = er
            .value(&role_id, now.map(|u| u.role.as_str()))
            .unwrap_or("viewer");
        let listed = now.and_then(|u| u.projects.as_ref());
        let stored = listed.map(|p| p.join(","));
        let ticked: Vec<&str> = er
            .value(&projects_id, stored.as_deref())
            .unwrap_or_default()
            .split(',')
            .collect();
        // Who has a list keeps one, without a box ticked too: every project
        // is a box of its own for them. A maintainer has a list, never all.
        let none = listed.is_some_and(Vec::is_empty);
        html! {
            (self.text("email", "Email", "email", now.map(|u| u.email.as_str())))
            (self.text("name", "Name", "text", now.and_then(|u| u.name.as_deref())))
            fieldset.field.picks aria-describedby=[er.described_by(&role_id)] {
                legend { "Role" }
                (er.message(&role_id))
                @for (i, (value, name, does)) in ROLES.iter().enumerate() {
                    label {
                        input id=[(i == 0).then_some(&role_id)] type="radio" name="role" value=(value) checked[role == *value];
                        span { strong { (name) } span.muted.small { (does) } }
                    }
                }
            }
            fieldset.field.picks aria-describedby=[er.described_by(&projects_id)] {
                legend { "Projects" }
                (er.message(&projects_id))
                @if none { p.small { "They see no project now." } }
                @if listed.is_some() && role != "maintainer" {
                    label { input type="checkbox" name="projects" value="*" checked[ticked.contains(&"*")]; span { "Every project" } }
                }
                @for (i, (id, name)) in self.projects.iter().enumerate() {
                    label {
                        input id=[(i == 0).then_some(&projects_id)] type="checkbox" name="projects" value=(id) checked[ticked.contains(&id.as_str())];
                        span { (name) }
                    }
                }
                @if listed.is_none() { small { "None ticked: every project. A maintainer then sees only the apps they create." } }
                @else if !none { small { "None ticked: they see no project." } }
            }
        }
    }
}

/// A button of a menu that asks first: the button, then its dialog.
fn asks(id: &str, icon: &str, label: &str, action: &str, text: &str) -> (Markup, Markup) {
    let dialog = ActionDialog {
        id,
        icon,
        label,
        action,
        submit: label,
        note: html! {},
        open: false,
    };
    (
        html! { button type="button" popovertarget=(id) { (label) "…" } },
        dialog_box(&dialog, html! { p { (text) } }, html! {}),
    )
}

const RESET: &str = "Their password stops working, with their authenticator app, and their sessions end. You get a one-time link for them to set a new password. It works for 24 hours.";
const DISABLE: &str =
    "Their sessions end at once. Their account stays, and you can let them in again.";
const UNLINK: &str =
    "Their sessions end. The next single sign-on with this email links the account it comes from.";
/// What removing a member does.
const GONE: &str = "Their account, their sign-in links and their API tokens are deleted.";

/// The ⋯ menu of a person, and the dialogs it opens.
fn menu(i: usize, r: &UserRow<'_>) -> Markup {
    use crate::detail::confirm_href;
    let u = r.user;
    let base = format!("/users/{}", u.id);
    let waits = matches!(r.status, "invited" | "expired");
    let who = u.name.as_deref().unwrap_or(&u.email);
    let post = |to: &str, label: &str| {
        html! { form method="post" action={ (base) "/" (to) } { button type="submit" { (label) } } }
    };
    let ask = |to: &str, icon: &str, label: &str, text: &str| {
        let (id, action) = (format!("{to}-{i}"), format!("{base}/{to}"));
        asks(&id, icon, label, &action, text)
    };
    let reset = (!u.disabled && r.status != "invited")
        .then(|| ask("reset-password", "shield", "Reset the password", RESET));
    let disable = (!u.disabled).then(|| ask("disable", "shield", "Disable sign-in", DISABLE));
    let unlink = u
        .oidc_sub
        .is_some()
        .then(|| ask("unlink", "shield", "Unlink single sign-on", UNLINK));
    let asked = [reset, disable, unlink];
    let label = format!("More for {who}");
    html! {
        (crate::page_parts::more_menu(&format!("user-more-{i}"), &label, html! {
            a href=(base) { "Edit" }
            @if !u.disabled { (post("link", if waits { "Resend the invitation" } else { "New sign-in link" })) }
            @for (button, _) in asked.iter().flatten() { (button) }
            @if u.disabled { (post("enable", "Let them sign in again")) }
            @if r.status == "invited" { a href=(confirm_href(&base, Confirm::Revoke)) { "Revoke the invitation…" } }
            a.danger href=(confirm_href(&base, Confirm::Delete)) { "Remove from the team…" }
        }))
        @for (_, dialog) in asked.iter().flatten() { (dialog) }
    }
}

/// One person of the list.
fn person(i: usize, r: &UserRow<'_>, v: &TeamView<'_>) -> Markup {
    let u = r.user;
    let name = u.name.as_deref();
    let last = u.last_sign_in.as_deref().map(|t| said(t, v.tz));
    html! {
        div.lrow {
            div.member {
                span.avatar.initial aria-hidden="true" { (crate::detail::monogram(name.unwrap_or(&u.email))) }
                div.ll-title {
                    strong { (name.unwrap_or(&u.email)) }
                    @if name.is_some() { span.muted.small { (u.email) } }
                    @if let Some(s) = standing(r.status, r.expires, v.tz) { span.small { (s) } }
                    @if r.tokens > 0 {
                        span.muted.small {
                            span { (r.tokens) @if r.tokens == 1 { " token" } @else { " tokens" } }
                            @match &r.tokens_used { Some(t) => { ", last used " (said(t, v.tz)) } None => ", never used" }
                        }
                    }
                }
            }
            span { (role_name(&u.role)) }
            span { (sees(u, v.projects)) }
            span.muted { (last.as_deref().unwrap_or("Not yet")) }
            div { (menu(i, r)) }
        }
    }
}

/// The team (#216, #1424).
pub fn users(v: &TeamView<'_>) -> Markup {
    let rows = v.rows;
    let waiting = |r: &&UserRow<'_>| matches!(r.status, "invited" | "expired");
    let invited = rows.iter().filter(waiting).count();
    let people = rows.len() - invited;
    let e = v.errors;
    layout(
        "Team",
        None,
        html! {
            (crate::page_head::admin_head(html! { "Who can sign in to OpenLens, and what each may do. The admin token always works, so nobody can lock you out. Viewers read. Maintainers also connect their apps. Admins manage everything." }, html! {
                (people) @if people == 1 { " person" } @else { " people" }
                @if invited > 0 { ", " (invited) " invited" }
            }, main_button("invite", "user-plus", "Invite someone")))
            @if let Some(n) = v.notice { (flash(n)) }
            @if let Some(l) = &v.link { (new_link(l)) }
            section.card.wide #team aria-labelledby="team-h" {
                (card_head("team-h", "Team", Some(html! { "Everyone who can sign in, what each may do, in which projects, and when they last came." }), html! {}))
                (dialog_box(
                    &ActionDialog {
                        id: "invite",
                        icon: "user-plus",
                        label: "Invite someone",
                        action: "/users",
                        submit: "Make the sign-in link",
                        note: html! { "OpenLens does not send it: you get a one-time link to give them." },
                        open: !e.is_empty(),
                    },
                    html! {
                        (e.summary())
                        (Fields { of: "invite", er: e, now: None, projects: v.projects }.all())
                    },
                    html! {},
                ))
                @if !v.q.is_empty() || rows.len() > ONE_SCREEN {
                    form.form-line method="get" action="/users" role="search" data-autosubmit {
                        label.field { "Find someone" input type="search" name="q" value=(v.q) placeholder="Name or email"; }
                        button.btn type="submit" { "Search" }
                    }
                }
                @if rows.is_empty() {
                    p.muted { @if v.q.is_empty() { "Nobody is invited yet." } @else { "Nobody matches." } }
                } @else {
                    (columns("people", &["Person", "Role", "Projects", "Last sign-in", ""], html! {
                        @for (i, r) in rows.iter().enumerate() { (person(i, r, v)) }
                    }))
                }
            }
        },
    )
}

/// The link just made: shown once.
fn new_link(l: &NewLink<'_>) -> Markup {
    let works = match l.hours {
        h if h % 24 == 0 && h > 24 => format!("{} days", h / 24),
        h => format!("{h} hours"),
    };
    html! {
        section.card.wide #link aria-labelledby="link-h" {
            h2 #link-h { "The sign-in link of " (l.email) }
            p { "Copy it now and send it yourself: OpenLens does not send it, and shows it only once. It works one time, for " (works) "." }
            (crate::rows::copy_text("login-link", "The sign-in link", l.link))
            (crate::copy_button::script())
        }
    }
}

/// What the page of one person shows.
pub struct UserView<'a> {
    /// The person.
    pub user: &'a openlens_meta::User,
    /// `active`, `invited`, `expired` or `disabled`.
    pub status: &'a str,
    /// When the pending invitation ends, if one is open.
    pub expires: Option<DateTime<Utc>>,
    /// Every project: its id and its name.
    pub projects: &'a [(String, String)],
    /// The dialog to open (#681).
    pub confirm: Option<Confirm>,
    /// A refused change, with what was typed.
    pub errors: &'a FormErrors,
    /// The reader's time zone.
    pub tz: &'a str,
}

/// Edit one user: profile, access, sign-in, invitation and removal (#216):
/// the same choices as in the list.
pub fn user_edit(v: &UserView<'_>) -> Markup {
    use crate::detail::{confirm_dialog, confirm_href, danger_item, danger_zone, typed_form};
    let (u, status) = (v.user, v.status);
    let base = format!("/users/{}", u.id);
    let line = standing(status, v.expires, v.tz);
    layout(
        "Team",
        None,
        html! {
            (crate::page_head::page_head(&crate::page_head::PageHead {
                title: u.name.as_deref().unwrap_or(&u.email),
                about: None,
                line: html! { a href="/users" { "Team" } @if let Some(s) = &line { " · " (s) } },
                actions: html! {},
            }))
            (v.errors.summary())
            section.card.wide aria-labelledby="access-h" {
                (card_head("access-h", "Profile and access", None, html! {}))
                form.form-body method="post" action=(base) {
                    (Fields { of: "user", er: v.errors, now: Some(u), projects: v.projects }.all())
                    div { button.btn.primary type="submit" { "Save" } }
                }
                p.muted.small { "A new email keeps their sessions and their history." }
            }
            section.card.wide aria-labelledby="sign-in-h" {
                (card_head("sign-in-h", "Sign-in", None, html! {}))
                (setting_rows(&sign_in(&base, u, status)))
            }
            (danger_zone("user-danger", "Danger zone", danger_item("Remove from the team",
                html! { (GONE) },
                html! { a.btn.danger-btn href=(confirm_href(&base, Confirm::Delete)) { "Remove…" } })))
            @if v.confirm == Some(Confirm::Delete) {
                (confirm_dialog(&format!("Remove {} from the team?", u.email), html! { (GONE) },
                    typed_form(&format!("{base}/delete"), &u.email, "Remove from the team", &base)))
            }
            @if v.confirm == Some(Confirm::Revoke) && status == "invited" {
                (crate::detail::word_dialog(&format!("Revoke the invitation of {}?", u.email),
                    html! { "Their invitation link stops working. Resend the invitation to let them in later." },
                    &format!("{base}/revoke"), Confirm::Revoke, "Revoke the invitation", &base))
            }
        },
    )
}

/// The lines about how a person signs in, when each applies.
fn sign_in<'a>(base: &str, u: &'a openlens_meta::User, status: &str) -> Vec<SettingRow<'a>> {
    let post = |to: &str, label: &str| {
        html! { form.inline method="post" action={ (base) "/" (to) } { button.btn.sm type="submit" { (label) } } }
    };
    let row = |label, value, note, action| SettingRow {
        label,
        value,
        note,
        action,
    };
    let mut rows = Vec::new();
    if u.disabled {
        let enable = post("enable", "Let them sign in again");
        rows.push(row("Sign-in", html! { "Disabled" }, "", enable));
    } else {
        let waits = matches!(status, "invited" | "expired");
        let (label, button) = if waits {
            ("Invitation", "Resend the invitation")
        } else {
            ("One-time link", "New sign-in link")
        };
        rows.push(row(
            label,
            html! { "You get a link that works for 7 days" },
            "",
            html! {
                (post("link", button))
                @if status == "invited" {
                    " " a.btn.sm href=(crate::detail::confirm_href(base, Confirm::Revoke)) { "Revoke the invitation…" }
                }
            },
        ));
        if status != "invited" {
            let reset = post("reset-password", "Reset the password");
            rows.push(row(
                "Password",
                html! { "Never shown, not even to you" },
                RESET,
                reset,
            ));
        }
        let disable = post("disable", "Disable sign-in");
        rows.push(row("Sign-in", html! { "Allowed" }, DISABLE, disable));
    }
    if u.oidc_sub.is_some() {
        let from = u.oidc_iss.as_deref().unwrap_or("your identity provider");
        rows.push(row(
            "Single sign-on",
            html! { "Linked to one account at " (from) },
            UNLINK,
            post("unlink", "Unlink single sign-on"),
        ));
    }
    rows
}

#[cfg(test)]
#[path = "users_page_tests.rs"]
mod tests;
