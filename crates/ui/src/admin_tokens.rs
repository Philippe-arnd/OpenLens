//! The API tokens page of the administration (#1425): one line per token,
//! with what it may do in words.

use super::*;
use crate::components::{ActionDialog, dialog_box, main_button};
use crate::draw::Tone;
use crate::rows::{line_title, state};
use crate::setting_line::{card_head, columns};

/// One scoped API token in Administration → API tokens (#342), never its value.
pub struct TokenRow {
    /// Id, to revoke it.
    pub id: String,
    /// What it is for.
    pub label: String,
    /// `read`, `write`, `admin` or `erase`.
    pub scope: String,
    /// The projects it reaches (`None`: all).
    pub projects: Option<Vec<String>>,
    /// RFC 3339.
    pub created_at: String,
    /// RFC 3339.
    pub last_used: Option<String>,
    /// The client that last used it, as a person reads it (#778).
    pub last_client: Option<String>,
    /// Its owner as a person reads them (#807); `None`: no owner yet.
    pub owner: Option<String>,
    /// Not used for 90 days (a mark, never an expiry).
    pub unused: bool,
    /// A `write` token whose owner is a viewer: it reads only (#844).
    pub reads_only: bool,
}

/// Everything Administration → API tokens shows (#342).
pub struct TokensView {
    /// The tokens.
    pub tokens: Vec<TokenRow>,
    /// The team members a token may belong to, `(id, name)`, the instance
    /// owner first (#807).
    pub members: Vec<(String, String)>,
    /// The member picked by default as a new token's owner: the admin
    /// looking.
    pub me: Option<String>,
    /// The owner the list is filtered by (`none`: tokens without owner).
    pub owner_filter: Option<String>,
    /// How many tokens have no owner yet (made before owners existed).
    pub without_owner: usize,
    /// Every project, `(id, name)`, to limit a new token.
    pub projects: Vec<(String, String)>,
    /// A token just created: shown once, here.
    pub created: Option<String>,
    /// What just happened.
    pub notice: Option<String>,
    /// What went wrong.
    pub error: Option<String>,
    /// A refused creation, with what was typed: its dialog opens again.
    pub errors: FormErrors,
    /// The reader's time zone.
    pub tz: String,
    /// `?confirm=sign-out` opens the dialog of *Sign out everywhere* (#545).
    pub confirm: Option<Confirm>,
    /// `?confirm=revoke&item=<id>` opens the dialog revoking that token
    /// (#681).
    pub pending: Option<Pending>,
    /// An agent used the admin token in the last 7 days: which and when
    /// (#778).
    pub admin_token_agent: Option<String>,
}

/// What each scope may do: its value, its name, and in words.
const SCOPES: [(&str, &str, &str); 4] = [
    (
        "read",
        "Reads",
        "Enough for an agent that answers questions",
    ),
    (
        "write",
        "Reads and writes",
        "Also changes projects: features, releases, flags, rules",
    ),
    (
        "admin",
        "Everything, as an admin",
        "The same rights as the admin token",
    ),
    (
        "erase",
        "Only erases people",
        "For an app that erases whoever leaves it. Exactly one project",
    ),
];

/// "reads and writes".
fn may(scope: &str) -> &str {
    match scope {
        "read" => "reads",
        "write" => "reads and writes",
        "admin" => "everything, as an admin",
        "erase" => "only erases people",
        other => other,
    }
}

/// The owner as a person reads them.
fn owner_words(t: &TokenRow) -> &str {
    match t.owner.as_deref() {
        None => "No owner",
        Some("owner") => "The instance owner",
        Some(o) => o,
    }
}

/// "since 2 September", or never and when it was made.
fn last_use(t: &TokenRow, tz: &str) -> String {
    let day = |at: &str| crate::person_story::short_day(at, tz);
    match t.last_used.as_deref() {
        Some(at) => format!("has not been used since {}", day(at)),
        None => format!("has never been used. It was made on {}", day(&t.created_at)),
    }
}

/// Tokens named in the sentence; the others are counted.
const NAMED: usize = 3;

/// The tokens nobody uses, as facts.
fn nobody_uses(v: &TokensView) -> Markup {
    let all: Vec<&TokenRow> = v.tokens.iter().filter(|t| t.unused).collect();
    html! {
        @if !all.is_empty() {
            p {
                @for t in all.iter().take(NAMED) { strong { (t.label) } " " (last_use(t, &v.tz)) ". " }
                @match all.len().saturating_sub(NAMED) {
                    0 => {}
                    1 => "1 other has not been used for a long time either."
                    n => { (n) " others have not been used for a long time either." }
                }
            }
        }
    }
}

/// *Create a token*: open again after a refusal, with what was typed.
fn create(v: &TokensView) -> Markup {
    let e = &v.errors;
    let owner = e.value("token-owner", v.me.as_deref());
    let scope = e.value("token-scope", None).unwrap_or("read");
    let ticked: Vec<&str> = e
        .value("token-projects", None)
        .unwrap_or_default()
        .split(',')
        .collect();
    dialog_box(
        &ActionDialog {
            id: "create-token",
            icon: "key",
            label: "Create a token",
            action: "/settings/tokens",
            submit: "Create the token",
            note: html! { "It is shown only once." },
            open: !e.is_empty(),
        },
        html! {
            (e.summary())
            label.field { "What it is for" (e.message("token-label"))
                input #token-label type="text" name="label" maxlength="100" required value=[e.value("token-label", None)]
                    aria-invalid=[e.invalid("token-label")] aria-describedby=[e.described_by("token-label")]; }
            label.field { "Owner"
                select #token-owner name="owner" {
                    @for (id, name) in &v.members { option value=(id) selected[owner == Some(id.as_str())] { (name) } }
                }
                small { "A token never reaches further than its owner. It stops with them." }
            }
            fieldset.field.picks {
                legend { "What it may do" }
                @for (value, name, does) in SCOPES {
                    label { input type="radio" name="scope" value=(value) checked[scope == value]; span { strong { (name) } span.muted.small { (does) } } }
                }
            }
            @if !v.projects.is_empty() {
                fieldset.field.picks {
                    legend { "Projects" }
                    @for (id, name) in &v.projects {
                        label { input type="checkbox" name="project" value=(id) checked[ticked.contains(&id.as_str())]; span { (name) } }
                    }
                    small { "None ticked: every project." }
                }
            }
        },
        html! {},
    )
}

/// One token.
fn line(t: &TokenRow, v: &TokensView) -> Markup {
    let named = |id: &String| {
        let known = v.projects.iter().find(|(i, _)| i == id);
        known.map_or_else(|| id.clone(), |(_, name)| name.clone())
    };
    let projects = match &t.projects {
        Some(p) => p.iter().map(named).collect::<Vec<_>>().join(", "),
        None => "all projects".to_owned(),
    };
    let what = format!("{}, {}, {projects}", owner_words(t), may(&t.scope));
    let ago = |at: &str| match chrono::DateTime::parse_from_rfc3339(at) {
        Ok(d) => crate::replay_story::when(d.with_timezone(&chrono::Utc), &v.tz),
        Err(_) => local_time(at, &v.tz, false),
    };
    html! {
        div.lrow {
            div {
                (line_title(&t.label, &what))
                @if t.reads_only { div.small { "It reads only, because its owner is a viewer." } }
                @if t.owner.is_none() {
                    form.inline method="post" action={ "/settings/tokens/" (t.id) "/owner" } {
                        select name="owner" aria-label={ "Owner of " (t.label) } {
                            @for (id, name) in &v.members { option value=(id) { (name) } }
                        }
                        " " button.btn.sm type="submit" { "Give it an owner" }
                    }
                }
            }
            div {
                @match &t.last_used {
                    Some(at) => { (state("Used", Tone::Better)) " " (ago(at)) @if let Some(c) = &t.last_client { span.muted.small { " by " (c) } } }
                    None => { (state("Never used", Tone::Quiet)) div.muted.small { "Made " (ago(&t.created_at)) } }
                }
            }
            a.btn.ghost.sm href=(crate::detail::confirm_item_href("/settings/tokens", Confirm::Revoke, &t.id)) { "Revoke…" }
        }
    }
}

/// The filter by owner, when the tokens have several.
fn by_owner(v: &TokensView) -> Markup {
    let mut owners: Vec<_> = v.tokens.iter().map(|t| &t.owner).collect();
    owners.sort();
    owners.dedup();
    let now = v.owner_filter.as_deref();
    html! {
        @if owners.len() > 1 || now.is_some() {
            form.form-line method="get" action="/settings/tokens" {
                label.field { "Owner"
                    select name="owner" {
                        option value="" { "Every owner" }
                        @for (id, name) in &v.members { option value=(id) selected[now == Some(id.as_str())] { (name) } }
                        option value="none" selected[now == Some("none")] { "No owner" }
                    }
                }
                button.btn type="submit" { "Show" }
            }
        }
    }
}

/// Administration → API tokens and sessions (#342, #1425).
pub fn tokens(v: &TokensView) -> Markup {
    let n = v.tokens.len();
    let count = html! { (n) @if n == 1 { " token" } @else { " tokens" } @if v.owner_filter.is_some() { " shown" } };
    layout(
        "API tokens",
        None,
        html! {
            (crate::page_head::admin_head(html! { "Tokens for agents, the command line and scripts. A token never reaches further than its owner, and stops with them. It never opens the pages of OpenLens. The tokens of a disabled person stop until they can sign in again; those of a removed person are revoked." }, count, main_button("create-token", "key", "Create a token")))
            @if v.without_owner > 0 {
                p.alert role="status" { (v.without_owner) @if v.without_owner == 1 { " token has" } @else { " tokens have" } " no owner. They work until you give them one or revoke them." }
            }
            @if let Some(n) = &v.notice { (flash(n)) }
            @if let Some(e) = &v.error { p.alert role="alert" { (e) } }
            @if let Some(who) = &v.admin_token_agent { (crate::admin_token_warning(who)) }
            @if let Some(t) = &v.created {
                section.card.wide aria-labelledby="new-token-h" {
                    h2 #new-token-h { "Your new token" }
                    p { "Copy it now: it is shown only once. Give it to its owner in a private message." }
                    (crate::rows::copy_text("new-token", "The new token", t))
                    (crate::copy_button::script())
                }
            }
            section.card.wide #tokens aria-labelledby="tokens-h" {
                (card_head("tokens-h", "Tokens", Some(html! { "A token lets an agent or a script use OpenLens, with the rights of its owner at most. Revoke one that nobody uses." }), html! {}))
                (nobody_uses(v))
                (create(v))
                (by_owner(v))
                @if v.tokens.is_empty() { p.muted { "No token here." } } @else {
                    (columns("tokens", &["Token", "Last use", ""], html! { @for t in &v.tokens { (line(t, v)) } }))
                }
            }
            @let what = "Signs out every browser that is logged in, except yours. People log in again with a sign-in link, single sign-on or the admin token. API tokens and the admin token keep working.";
            (crate::detail::danger_zone("sessions-danger", "Danger zone", crate::detail::danger_item("Sign out everywhere",
                html! { (what) },
                html! { a.btn.danger-btn href=(crate::detail::confirm_href("/settings/tokens", Confirm::SignOut)) { "Sign out everywhere…" } })))
            @if v.confirm == Some(Confirm::SignOut) {
                (crate::detail::confirm_dialog("Sign out every other session?", html! { (what) }, html! {
                    form.confirm-form method="post" action="/settings/sessions/revoke" {
                        div.actions {
                            a.btn href="/settings/tokens" autofocus { "Cancel" }
                            button.btn.danger-solid type="submit" { "Sign out everywhere" }
                        }
                    }
                }))
            }
            // `?confirm=revoke&item=<id>`: the dialog revoking that token (#681).
            @for t in v.tokens.iter().filter(|t| Pending::asks(v.pending.as_ref(), Confirm::Revoke, &t.id)) {
                (crate::detail::word_dialog(&format!("Revoke the token {}?", t.label),
                    html! { "Whatever uses it is refused from then on. There is no undo: make a new token instead." },
                    &format!("/settings/tokens/{}/revoke", crate::url_enc(&t.id)), Confirm::Revoke, "Revoke", "/settings/tokens"))
            }
        },
    )
}

#[cfg(test)]
#[path = "admin_tokens_tests.rs"]
mod tests;
