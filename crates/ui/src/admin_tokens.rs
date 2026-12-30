//! The API tokens page of the administration.

use super::*;

/// One scoped API token in Settings → API tokens (#342), never its value.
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
    /// Not used for 90 days: worth revoking (a mark, never an expiry).
    pub unused: bool,
    /// A `write` token whose owner is a viewer: it reads only (#844).
    pub reads_only: bool,
}

/// Everything Settings → API tokens shows (#342).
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
    /// `?confirm=sign-out` opens the dialog of *Sign out everywhere* (#545).
    pub confirm: Option<Confirm>,
    /// `?confirm=revoke&item=<id>` opens the dialog revoking that token
    /// (#681).
    pub pending: Option<Pending>,
    /// An agent used the admin token in the last 7 days: which and when
    /// (#778).
    pub admin_token_agent: Option<String>,
}

/// Settings → API tokens and sessions (#342).
pub fn tokens(v: &TokensView) -> Markup {
    let when = |t: &str| t.get(..16).unwrap_or(t).replace('T', " ");
    layout(
        "API tokens",
        None,
        html! {
            div.heading { div {
                h1 { "API tokens" }
                p.muted { "Tokens for the CLI, MCP and scripts. " code { "read" } " reads (enough for " code { "openlens-cli mcp" } "), " code { "write" } " also changes projects, " code { "admin" } " does everything the admin token does. " code { "erase" } " only erases people, in one project: for an app that erases whoever leaves it. A token never opens dashboard pages." }
                p.muted { "Every token belongs to a team member and never reaches further than they do: a disabled member's tokens stop working until they are enabled, a removed member's are revoked." }
            } }
            @if v.without_owner > 0 {
                p.alert role="status" { (v.without_owner) @if v.without_owner == 1 { " token has" } @else { " tokens have" } " no owner: made before tokens belonged to someone, they keep working until you assign or revoke them." }
            }
            @if let Some(n) = &v.notice { (crate::components::flash(n)) }
            @if let Some(e) = &v.error { p.alert role="alert" { (e) } }
            @if let Some(who) = &v.admin_token_agent { (crate::admin_token_warning(who)) }
            @if let Some(t) = &v.created {
                section.card.wide {
                    h2.mint { (icon("task")) "Your new token" }
                    p { "Copy it now: it is stored hashed and will not be shown again. Hand it to its owner through a private channel." }
                    pre.snippet { code { (t) } }
                }
            }
            (crate::components::action_dialog(
                &crate::components::ActionDialog {
                    id: "create-token",
                    icon: "key",
                    label: "Create a token",
                    action: "/settings/tokens",
                    submit: "Create the token",
                    note: html! { "The token is shown once, then stored hashed." },
                    open: false,
                },
                html! {
                    div.form-grid {
                        label.field { "Label" input type="text" name="label" maxlength="100" placeholder="what it is for" required; small { "Shown in the table below, never the token itself." } }
                        label.field { "Owner"
                            select name="owner" {
                                @for (id, name) in &v.members {
                                    option value=(id) selected[v.me.as_deref() == Some(id.as_str())] { (name) }
                                }
                            }
                            small { "The token reaches no further than its owner: a viewer holds read only, and only an admin holds admin or erase." }
                        }
                        label.field { "Scope"
                            select name="scope" {
                                option value="read" { "read" }
                                option value="write" { "write" }
                                option value="admin" { "admin" }
                                option value="erase" { "erase" }
                            }
                            small { "read is enough for " code { "openlens-cli mcp" } ". erase is for exactly one project: tick it below." }
                        }
                        @if !v.projects.is_empty() {
                            fieldset.field.wide {
                                legend { "Projects (none ticked: all)" }
                                @for (id, name) in &v.projects {
                                    label.check { input type="checkbox" name="project" value=(id); " " (name) }
                                }
                            }
                        }
                    }
                },
            ))
            (crate::tables::TableCard {
                label: "Tokens",
                head: html! {
                    h2 { (icon("shield")) "Tokens" }
                    form method="get" action="/settings/tokens" {
                        select name="owner" aria-label="Owner" {
                            option value="" { "Every owner" }
                            @for (id, name) in &v.members {
                                option value=(id) selected[v.owner_filter.as_deref() == Some(id.as_str())] { (name) }
                            }
                            option value="none" selected[v.owner_filter.as_deref() == Some("none")] { "No owner" }
                        }
                        " " button.ghost type="submit" { "Filter" }
                    }
                },
                cols: &[
                    crate::tables::Col::Shown("Label"), crate::tables::Col::Shown("Owner"),
                    crate::tables::Col::Shown("Scope · projects"), crate::tables::Col::Shown("Created"),
                    crate::tables::Col::Shown("Last used"), crate::tables::Col::Hidden("Actions"),
                ],
                body: html! {
                    @if v.tokens.is_empty() { tr { td.muted colspan="6" { "No token here." } } }
                    @for t in &v.tokens {
                        tr {
                            td { (t.label) br; span.small.muted.mono { (t.id) } }
                            td.small {
                                @match &t.owner {
                                    Some(o) => (o),
                                    None => {
                                        span.muted { "No owner" }
                                        form method="post" action={ "/settings/tokens/" (t.id) "/owner" } {
                                            select name="owner" aria-label="Owner" {
                                                @for (id, name) in &v.members { option value=(id) { (name) } }
                                            }
                                            " " button.ghost type="submit" { "Assign" }
                                        }
                                    }
                                }
                            }
                            td.small {
                                span class={ "tag tone-" (match t.scope.as_str() { "admin" | "erase" => "bad", "write" => "warn", _ => "info" }) } { (t.scope) }
                                " · "
                                @match &t.projects { Some(p) => (p.join(", ")), None => span.muted { "all projects" } }
                                @if t.reads_only { br; span.tag.tone-warn title="Its owner is a viewer: make them an App maintainer (Team) for it to write again, or revoke it." { "reads only: owner is a viewer" } }
                            }
                            td.when.muted { (when(&t.created_at)) }
                            td.when.muted {
                                (t.last_used.as_deref().map(when).unwrap_or_else(|| "Never used".into()))
                                @if let Some(c) = &t.last_client { br; span.small { (c) } }
                                @if t.unused { br; span.tag.tone-warn { "unused, consider revoking" } }
                            }
                            td { a.btn.ghost href=(crate::detail::confirm_item_href("/settings/tokens", Confirm::Revoke, &t.id)) { "Revoke…" } }
                        }
                    }
                },
                foot: html! {},
            }
            .render())
            @let what = "Signs out every browser that is logged in, yours excepted: people log in again with a login link, SSO or the admin token. API tokens and the admin token keep working.";
            (crate::detail::danger_zone("sessions-danger", "Sessions", crate::detail::danger_item("Sign out everywhere",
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
                    html! { "Whatever uses it is refused from then on. There is no undo: create a new token instead." },
                    &format!("/settings/tokens/{}/revoke", crate::url_enc(&t.id)), Confirm::Revoke, "Revoke", "/settings/tokens"))
            }
        },
    )
}
