//! Storage and backups, tickets, Ask, API tokens and AI settings.
//!
//! Moved out of `lib.rs` as is (#307).

use super::*;

/// The backup plan as the page shows it.
pub struct BackupPlan {
    /// `off`, `daily` or `weekly`.
    pub schedule: String,
    /// Hour, UTC.
    pub hour: u8,
    /// 1 (Monday) to 7.
    pub weekday: u8,
    /// Copies kept.
    pub keep: usize,
    /// Folder as set (empty: default).
    pub dir: String,
    /// Folder used.
    pub folder: String,
    /// Also to S3.
    pub to_s3: bool,
}

/// One backup run.
pub struct BackupRun {
    /// When (RFC 3339).
    pub at: String,
    /// Succeeded.
    pub ok: bool,
    /// Files copied.
    pub files: usize,
    /// Size on disk.
    pub bytes: u64,
    /// Duration.
    pub secs: f64,
    /// Local copy.
    pub dest: String,
    /// S3 object, if uploaded.
    pub s3: Option<String>,
    /// Why it failed.
    pub error: Option<String>,
    /// `schedule` or `manual`.
    pub how: String,
}

/// Everything Settings → Storage and backups shows (#218).
pub struct StorageView {
    /// The S3 settings come from `OPENLENS_S3_*` (read-only here).
    pub from_env: bool,
    /// Bucket.
    pub bucket: Option<String>,
    /// Region.
    pub region: Option<String>,
    /// Endpoint.
    pub endpoint: Option<String>,
    /// Prefix.
    pub prefix: Option<String>,
    /// Access key id.
    pub access_key: Option<String>,
    /// A secret is stored (never shown).
    pub secret_set: bool,
    /// The destination is usable (the secret opens).
    pub secret_ok: bool,
    /// Last good copy.
    pub last_ok: Option<String>,
    /// Objects in the last copy.
    pub last_objects: Option<String>,
    /// Last error.
    pub last_error: Option<String>,
    /// Backup plan.
    pub plan: BackupPlan,
    /// Newest first.
    pub history: Vec<BackupRun>,
    /// A backup runs now.
    pub running: bool,
    /// A local copy can be downloaded.
    pub has_latest: bool,
    /// The data folder.
    pub data_dir: String,
    /// The cold tier is on (#417): old days live on S3 only.
    pub cold_on: bool,
    /// Its switch comes from `OPENLENS_S3_COLD`.
    pub cold_from_env: bool,
    /// Why it moves nothing although on.
    pub cold_blocked: Option<String>,
    /// Days whose only copy is on S3 now.
    pub cold_days: usize,
    /// What the disk allows (#632): the engine's `capacity.get`, or why
    /// it failed.
    pub capacity: Result<openlens_engine::capacity::Capacity, String>,
    /// What is on S3 only (#1227).
    pub s3: crate::S3Holdings,
    /// After an action.
    pub notice: Option<String>,
    /// After a failed action.
    pub error: Option<String>,
    /// The form that failed (v3 B6): its dialog comes back open with the
    /// error inside, the values above being what was typed (secrets
    /// excepted).
    pub failed: Option<StorageForm>,
}

/// A form of Settings → Storage whose save can fail.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum StorageForm {
    /// The S3 copy.
    S3,
    /// The backup plan.
    Backups,
}

pub(crate) fn bytes(n: u64) -> String {
    match n {
        0..1024 => format!("{n} B"),
        1024..1_048_576 => format!("{:.0} kB", n as f64 / 1024.0),
        1_048_576..1_073_741_824 => format!("{:.1} MB", n as f64 / 1_048_576.0),
        _ => format!("{:.2} GB", n as f64 / 1_073_741_824.0),
    }
}

/// One ticket in the list.
pub struct TicketRow {
    /// Title.
    pub title: String,
    /// insight, release, error, goal, map, route or retire.
    pub kind: String,
    /// Day recorded.
    pub created: String,
    /// The issue.
    pub url: Option<String>,
    /// The metric it should move.
    pub metric: Option<String>,
    /// The release that shipped it.
    pub shipped_in: Option<String>,
    /// Its issue was closed without being done: no release will ship it.
    pub dropped: bool,
    /// (conclusion, reason) of the finding on it.
    pub outcome: Option<(String, String)>,
    /// Who concluded and when, with the days measured.
    pub by: Option<String>,
    /// What was predicted of it and concluded (#1092).
    pub memory: Option<openlens_engine::commands::learnings::Tried>,
}

/// The tag tone of what a ticket did.
fn effect_tone(word: &str) -> &'static str {
    match word {
        "improved" => "good",
        "worse" => "bad",
        _ => "warn",
    }
}

/// Tickets and the learning log (#245, #551): an empty state until the
/// first ticket, else the tickets as a table; then the GitHub connection
/// as a form card (instance admins, D-254). OpenLens creates no ticket
/// (D-166): the agent files the issue and records its link, and it shows here.
/// `token`: one is stored, for every project, with or without a repository.
pub fn tickets(
    p: &ProjectInfo<'_>,
    rows: &[TicketRow],
    calibration: &[openlens_engine::commands::learnings::predictions::Calibration],
    (repo, token): (&str, bool),
    admin: bool,
) -> Markup {
    let measured: Vec<&TicketRow> = rows
        .iter()
        .filter(|r| r.outcome.as_ref().is_some_and(|o| o.0 != "no metric"))
        .collect();
    let improved = measured
        .iter()
        .filter(|r| r.outcome.as_ref().is_some_and(|o| o.0 == "improved"))
        .count();
    layout(
        "Tickets",
        Some(p),
        html! {
            div.heading { div {
                h1 { "Tickets" }
                p.muted { "From a finding to an issue, a release, and what it did: your agent files the issue with its own tools and records its link here; OpenLens follows it to the release that ships it and measures its metric whenever it is asked. Your agent reads those numbers and concludes, when the evidence is enough. The findings to act on, ranked, with what agents propose: " a href={ "/p/" (p.id) "/actions" } { "Next actions" } "." }
            } }
            @if !measured.is_empty() {
                // no_detail (#409): the measured tickets are listed below.
                section.tiles aria-label="Learning" {
                    (tile("mint", "star", "Changes that moved their metric", &format!("{improved} of {}", measured.len()), "as concluded on each ticket below"))
                }
            }
            @if rows.is_empty() {
                section.card.empty aria-labelledby="no-tickets" {
                    (crate::tables::empty_art())
                    div {
                        h2 #no-tickets { "No ticket yet" }
                        p { "Ask your agent to file it; it will appear here. It reads the finding's draft (" code { "ticket_draft" } "), files the issue in your tracker, then records its link (" code { "record_ticket" } "): OpenLens follows it to the release that ships it and measures the effect on request." }
                        div.actions {
                            a.btn.primary href={ "/p/" (p.id) } { "Open the Focus board" }
                            a.btn href={ "/p/" (p.id) "/errors" } { "Errors" }
                        }
                    }
                }
            } @else {
                (crate::tables::TableCard {
                    label: "Tickets",
                    head: html! { h2 { (icon("task")) "Tickets" } },
                    cols: &[
                        crate::tables::Col::Shown("Ticket"), crate::tables::Col::Shown("From"),
                        crate::tables::Col::Shown("Metric"), crate::tables::Col::Shown("Shipped in"),
                        crate::tables::Col::Shown("Effect"),
                    ],
                    body: html! { @for r in rows {
                        tr {
                            th scope="row" { @match &r.url { Some(u) => a href=(u) { (r.title) }, None => (r.title) } br; span.muted.small { (r.created) } }
                            td { span.tag.tone-info { (openlens_engine::commands::tickets::from_words(&r.kind)) } }
                            td.small { (r.metric.as_deref().unwrap_or("—")) }
                            td.small { @match &r.shipped_in { Some(s) => a href=(crate::releases::link(p.id, s)) { code { (s) } }, None => span.muted { @if r.dropped { "closed, not done" } @else { "not yet" } } } }
                            td.small { @match &r.outcome {
                                Some((w, ev)) => { span class={ "tag tone-" (effect_tone(w)) } { (openlens_engine::findings::words(w)) } br; span.muted { (ev) } @if let Some(by) = &r.by { br; span.muted { (by) } } },
                                None => span.muted { @if r.shipped_in.is_some() { "Not analysed yet" } @else if r.dropped { "—" } @else { "waiting" } },
                            } (crate::product_memory::beside(r.memory.as_ref())) }
                        }
                    } },
                    foot: html! {},
                }
                .render())
                (crate::product_memory::calibration(calibration, rows.iter().any(|r| r.memory.as_ref().is_some_and(|m| !m.predictions.is_empty()))))
            }
            @if admin {
                form.card.wide.form-card method="post" action={ "/p/" (p.id) "/tickets/target" } aria-labelledby="github-h" {
                    div.section-head {
                        h2 #github-h { (icon("code")) "GitHub" }
                        p { @if token { span.tag.tone-good { (icon("task")) "token stored" } } @else { span.tag { "no token" } } }
                    }
                    div.form-grid {
                        label.field { "Repository" input type="text" name="repo" value=(repo) placeholder="owner/name" maxlength="140"; small { "The app's repository, as owner/name: issues recorded on it are followed." } }
                        label.field { "Token"
                            input type="password" name="token" autocomplete="off" placeholder=(if token { "stored (leave empty to keep it)" } else { "fine-grained, Issues: read and write" });
                            small { "Stored encrypted (or set " code { "OPENLENS_GITHUB_TOKEN" } ") and shared by every project." }
                        }
                    }
                    (crate::project_settings::form_foot("Save", html! { "OpenLens opens no issue. It reads the recorded issues on this repository to know when they close, and comments the finding on them. Without it, your agent records the day an issue closed." }))
                }
            } @else if repo.is_empty() || !token {
                p.muted.small { "An instance admin links the app's GitHub repository here." }
            }
        },
    )
}

/// One question and its answer in Ask (#244), as kept: no raw tool results.
#[derive(Debug, Clone, serde::Serialize, serde::Deserialize, PartialEq)]
pub struct AskTurn {
    /// When (RFC 3339).
    pub at: String,
    /// The question.
    pub question: String,
    /// The answer.
    pub answer: String,
    /// (label, link or query) behind the answer.
    #[serde(default)]
    pub evidence: Vec<(String, String)>,
    /// Tokens used.
    #[serde(default)]
    pub tokens: i64,
    /// Of them, read from the provider's cache.
    #[serde(default)]
    pub cached: i64,
    /// A change waiting for confirmation: (token, plain description).
    #[serde(default)]
    pub pending: Option<(String, String)>,
}

/// What the Ask page shows (#244).
pub struct AskView<'a> {
    /// Project.
    pub p: &'a ProjectInfo<'a>,
    /// Provider and model when Ask is on.
    pub on: Option<String>,
    /// My conversation, oldest first.
    pub turns: &'a [AskTurn],
    /// The page I came from.
    pub from: Option<&'a str>,
    /// An error to show.
    pub error: Option<&'a str>,
    /// Tokens used today in the project.
    pub used: i64,
    /// Daily budget.
    pub budget: i64,
    /// Admins confirm changes.
    pub admin: bool,
    /// Person-level detail is allowed for the project now.
    pub person_level: bool,
}

/// Ask OpenLens (#244, #549): when no model is set up, one empty state;
/// else each answer as a card, then the question as a form card.
pub fn ask(v: &AskView<'_>) -> Markup {
    let p = v.p;
    let n = v.turns.len();
    layout(
        "Ask",
        Some(p),
        html! {
            div.heading { div {
                h1 { "Ask" }
                p.muted { "Ask about this project in your words. The answer comes with the numbers and the pages behind it. Changes are only proposed: an admin confirms them." }
            } }
            @if let Some(e) = v.error { p.alert role="alert" { (e) } }
            @match &v.on {
                None => (crate::live_screens::ask_off(v.admin)),
                Some(on) => {
                    @for (i, t) in v.turns.iter().enumerate() {
                        article.card.answer-card id=[(i + 1 == n).then_some("last")] {
                            div.q {
                                h2 { (t.question) }
                                span.muted.small { (t.at.get(..16).unwrap_or(&t.at).replace('T', " ")) }
                            }
                            div.answer {
                                @for para in t.answer.split("\n\n") {
                                    @let lines: Vec<&str> = para.lines().collect();
                                    @if lines.iter().all(|l| l.trim_start().starts_with("- ")) && !lines.is_empty() {
                                        ul { @for l in &lines { li { (l.trim_start().trim_start_matches("- ")) } } }
                                    } @else if lines.iter().all(|l| l.starts_with("? ")) && !lines.is_empty() {
                                        ul.follow { @for l in &lines { li { form.inline method="post" action={ "/p/" (p.id) "/ask" } {
                                            input type="hidden" name="question" value=(l.trim_start_matches("? "));
                                            button.ghost type="submit" { (l.trim_start_matches("? ")) }
                                        } } } }
                                    } @else {
                                        p { @for (j, l) in lines.iter().enumerate() { @if j > 0 { br; } (l) } }
                                    }
                                }
                            }
                            @if let Some((token, desc)) = &t.pending {
                                div.pending {
                                    p { span.tag.tone-warn { (icon("bolt")) "Proposed change" } }
                                    pre.diff { ins { "+ " (desc) } }
                                    @if v.admin {
                                        form.inline method="post" action={ "/p/" (p.id) "/ask/confirm" } {
                                            input type="hidden" name="token" value=(token);
                                            button type="submit" { "Apply this change" }
                                        }
                                        span.muted.small { " Nothing changes until you click. The proposal expires in 30 minutes." }
                                    } @else { p.muted.small { "An admin can apply it." } }
                                }
                            }
                            div.answer-foot {
                                @if !t.evidence.is_empty() {
                                    details { summary.small { "Evidence (" (t.evidence.len()) ")" }
                                        ul.plain-list.small { @for (label, e) in &t.evidence {
                                            li { @if e.starts_with('/') { a href=(e) { (label) } } @else { (label) ": " code { (e) } } }
                                        } }
                                    }
                                }
                                span.muted.small { (t.tokens) " tokens" @if t.cached > 0 { ", " (t.cached) " from the cache" } }
                            }
                        }
                    }
                    form.card.form-card.ask-form method="post" action={ "/p/" (p.id) "/ask" } aria-label="Ask a question" {
                        div.form-grid {
                            label.field.wide for="ask-q" {
                                span { "Your question" @if let Some(f) = v.from { span.muted { " · about " code { (f) } } } }
                                textarea #ask-q name="question" rows="3" required maxlength="2000" placeholder="Why did writing drop in the last release?" {}
                                small { "The model sees the project's aggregates and definitions, never event properties, replays or emails (unless an admin allows person-level detail). Your conversation is kept 30 days." }
                            }
                        }
                        @if let Some(f) = v.from { input type="hidden" name="from" value=(f); }
                        label.check { input type="checkbox" name="deep"; " Investigate deeply (main model)" }
                        div.form-foot {
                            button.btn.primary type="submit" { "Ask" }
                            p {
                                (on) " · today " (compact(v.used)) " of " (compact(v.budget)) " tokens · "
                                a href={ "/p/" (p.id) "/ask/export.md" } { "Export" }
                                @if v.admin { " · " a href={ "/p/" (p.id) "/ask/sent" } { "What is sent" } }
                            }
                        }
                    }
                    section.card.ask-more aria-label="Conversation and privacy" {
                        form.inline method="post" action={ "/p/" (p.id) "/ask/clear" } { button.ghost type="submit" { "Forget this conversation" } }
                        @if v.admin {
                            form.inline method="post" action={ "/p/" (p.id) "/ask/privacy" } {
                                label.check { input type="checkbox" name="person_level" checked[v.person_level]; " Allow person-level detail (user ids in SQL) for this project" }
                                " " button.ghost type="submit" { "Save" }
                            }
                        }
                    }
                }
            }
        },
    )
}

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

/// Settings → AI (#244).
pub struct AiView<'a> {
    /// Env vars set it (the form is read-only then).
    pub from_env: bool,
    /// The preset the stored settings match (`custom`, or empty when off).
    pub preset: String,
    /// The presets offered (#406).
    pub presets: Vec<AiPreset>,
    /// The models the provider listed at the last save.
    pub models: Vec<String>,
    /// What runs now.
    pub active: Option<String>,
    /// Stored values.
    pub provider: String,
    /// Stored base URL.
    pub base_url: String,
    /// Stored model.
    pub model: String,
    /// Stored fast model.
    pub fast_model: String,
    /// A key is stored (never shown).
    pub key_set: bool,
    /// Daily tokens per project.
    pub budget: i64,
    /// Notice.
    pub notice: Option<&'a str>,
    /// Error.
    pub error: Option<&'a str>,
    /// The save just failed (v3 B6): the dialog comes back open with the
    /// error inside, the values above being what was typed (never the key).
    pub failed: bool,
}

/// One provider preset in the picker (#406).
pub struct AiPreset {
    /// Form value.
    pub id: &'static str,
    /// Shown name.
    pub label: &'static str,
    /// What a key looks like.
    pub key_hint: &'static str,
    /// Where to get a key.
    pub key_url: &'static str,
}

/// How the key and the token budget are handled, under the AI form.
fn ai_terms(budget: i64) -> Markup {
    html! {
        "The key is stored encrypted and never shown again; it only travels in a header to the provider. Each project may use " (compact(budget)) " tokens a day (" code { "OPENLENS_LLM_DAILY_TOKENS" } "), and each person 30 questions an hour. Feedback themes, when a project's admin turns them on, use half of it at most. See docs/ai.md for LiteLLM and Ollama."
    }
}

/// The AI settings page: the model as values, edited in a dialog (v3
/// B6); the key is never shown, only whether one is stored.
pub fn ai_settings(v: &AiView<'_>) -> Markup {
    use crate::components::{ActionDialog, Edit, summary_card};
    let provider = match v.preset.as_str() {
        "" => "Off".to_owned(),
        "custom" => format!(
            "Custom ({})",
            if v.provider == "anthropic" {
                "Anthropic Messages"
            } else {
                "OpenAI Chat Completions"
            }
        ),
        id => v
            .presets
            .iter()
            .find(|p| p.id == id)
            .map_or_else(|| id.to_owned(), |p| p.label.to_owned()),
    };
    let models = html! {
        @if v.model.is_empty() { span.muted { "Picked from the provider's list" } }
        @else { (v.model) " · fast: " (if v.fast_model.is_empty() { v.model.as_str() } else { v.fast_model.as_str() }) }
    };
    let rows = [
        ("Now", html! { (v.active.as_deref().unwrap_or("off")) }),
        ("Provider", html! { (provider) }),
        ("Models", models),
        (
            "API key",
            html! { @if v.key_set { "Stored" } @else { span.muted { "None" } } },
        ),
    ];
    // The provider stays a select: there are more presets than a
    // segmented control holds. The key hint follows the chosen preset
    // through :has() on `.ai-form` (no JavaScript).
    let edit = Edit {
        dialog: ActionDialog {
            id: "ai-edit",
            icon: "edit",
            label: "Edit the model",
            action: "/settings/ai",
            submit: "Save and check",
            note: html! { (ai_terms(v.budget)) },
            open: v.failed,
        },
        fields: html! {
            @if v.failed { @if let Some(e) = v.error { p.alert role="alert" { (e) } } }
            div.ai-form {
                div.form-grid {
                    label.field { "Provider"
                        select name="preset" {
                            option value="off" selected[v.preset.is_empty()] { "off" }
                            @for p in &v.presets {
                                option value=(p.id) selected[v.preset == p.id] { (p.label) }
                            }
                            option value="custom" selected[v.preset == "custom"] { "Custom (any OpenAI-compatible server, Azure, LiteLLM, vLLM…)" }
                        }
                        small { "Off: Ask is turned off." }
                    }
                    label.field { "API key"
                        input type="password" name="key" autocomplete="off" placeholder=(if v.key_set { "stored for this address (empty keeps it)" } else { "paste it here" });
                        small.key-help {
                            @for p in &v.presets {
                                span class={ "for-" (p.id) } { (p.label) " keys look like " code { (p.key_hint) } " · " a href=(p.key_url) rel="noopener" target="_blank" { "get one" } }
                            }
                        }
                    }
                    div.custom-only {
                        label.field { "Protocol"
                            select name="provider" {
                                option value="openai-compatible" selected[v.provider != "anthropic"] { "OpenAI Chat Completions" }
                                option value="anthropic" selected[v.provider == "anthropic"] { "Anthropic Messages" }
                            }
                            small { "What the server speaks." }
                        }
                    }
                    div.url-field {
                        label.field { "Base URL"
                            input type="url" name="base_url" value=(v.base_url) placeholder="empty: the preset's address · http://ollama:11434/v1 · http://litellm:4000/v1" maxlength="300";
                            small { "Empty: the preset's address." }
                        }
                    }
                }
                details.models open[v.preset == "custom"] {
                    summary { "Models" @if !v.model.is_empty() { " · " (v.model) " / " (if v.fast_model.is_empty() { v.model.as_str() } else { v.fast_model.as_str() }) } }
                    datalist id="ai-models" { @for m in &v.models { option value=(m) {} } }
                    div.form-grid {
                        label.field { "Model" input type="text" name="model" list="ai-models" value=(v.model) placeholder="picked from the provider's list" maxlength="120"; small { "For questions and investigations." } }
                        label.field { "Fast model" input type="text" name="fast_model" list="ai-models" value=(v.fast_model) placeholder="for short lookups" maxlength="120"; small { "For short lookups." } }
                    }
                }
            }
        },
        more: html! {
            @if v.key_set { button.btn.ghost type="submit" name="action" value="forget" formnovalidate { "Remove the key" } }
        },
    };
    layout(
        "AI",
        None,
        html! {
            (crate::components::page_header("AI",
                html! { "The model behind Ask. One setting covers every mode: Anthropic, or any server that speaks the OpenAI Chat Completions API (OpenAI, a LiteLLM proxy, OpenRouter, Azure OpenAI, Mistral, vLLM, a local Ollama)." },
                html! {}))
            @if let Some(n) = v.notice { (crate::components::flash(n)) }
            @if !v.failed { @if let Some(e) = v.error { p.alert role="alert" { (e) } } }
            @if v.from_env {
                section.card.wide {
                    h2.violet { (icon("spark")) "Model" }
                    p { "Now: " strong { (v.active.as_deref().unwrap_or("off")) } }
                    p.muted { "Set by the " code { "OPENLENS_LLM_*" } " environment variables, which win over this page." }
                    p.muted.small { (ai_terms(v.budget)) }
                }
            } @else {
                (summary_card("ai", "spark", "Model", &rows, Some(&edit)))
                // Test reads what is saved: one short request to the
                // provider to check the key.
                form.inline method="post" action="/settings/ai" {
                    button.btn type="submit" name="action" value="test" { "Test the saved model" }
                }
            }
        },
    )
}

/// The data directory as a page may print it (#551): its last component
/// only, since the full path can name a home directory.
pub(crate) fn data_dir_name(dir: &str) -> String {
    std::path::Path::new(dir)
        .file_name()
        .and_then(|n| n.to_str())
        .filter(|n| !n.is_empty())
        .map_or_else(|| "the data directory".to_owned(), ToOwned::to_owned)
}

/// A local path as a page may print it (#551): inside the data directory,
/// from the directory's last component on; elsewhere, its last component
/// only. Never the full path.
pub(crate) fn shown_path(path: &str, data_dir: &str) -> String {
    let p = std::path::Path::new(path);
    if !data_dir.is_empty()
        && let Ok(rest) = p.strip_prefix(data_dir)
    {
        let base = data_dir_name(data_dir);
        return if rest.as_os_str().is_empty() {
            base
        } else {
            format!("{base}/{}", rest.display())
        };
    }
    match p.file_name().and_then(|n| n.to_str()) {
        Some(name) if p.components().count() > 1 => format!("…/{name}"),
        Some(name) => name.to_owned(),
        None => "—".to_owned(),
    }
}

/// Settings → Storage and backups (#218, #551): what the disk allows
/// (#632), the S3 copy, the cold tier and the backup plan as values,
/// each edited in a dialog (v3 B6), the backup runs as a table, then how
/// to restore. Local paths are printed
/// from the data directory's name on, never in full.
pub fn storage(v: &StorageView) -> Markup {
    use crate::components::{ActionDialog, Edit, summary_card};
    let ro = v.from_env;
    let dir = data_dir_name(&v.data_dir);
    let folder = shown_path(&v.plan.folder, &v.data_dir);
    let day = [
        "Monday",
        "Tuesday",
        "Wednesday",
        "Thursday",
        "Friday",
        "Saturday",
        "Sunday",
    ];
    layout(
        "Storage and backups",
        None,
        html! {
            (crate::components::page_header("Storage and backups",
                html! { "The local data directory (" code { (dir) } ") holds your data. S3 keeps a copy of closed days, and, only if you turn the cold tier on, becomes the only copy of days older than 120 days. Backups are point-in-time copies you can restore." },
                html! {}))
            @if v.cold_days > 0 {
                p.alert role="status" { strong { (v.cold_days) " event days live only on S3." } " Losing the bucket, or a lifecycle rule that expires its objects, loses them. Keep the bucket and its versioning." }
            }
            @if let Some(n) = &v.notice { (crate::components::flash(n)) }
            // A failed save shows its error in its dialog, open.
            @if v.failed.is_none() { @if let Some(e) = &v.error { p.alert role="alert" { (e) } } }
            (crate::capacity::card(&v.capacity))
            (summary_card("s3", "layers", "S3-compatible copy", &[
                ("Bucket", html! { @match &v.bucket { Some(b) => code { (b) }, None => span.muted { "Not set: no copy is made" } } }),
                ("Where", html! {
                    (v.endpoint.as_deref().filter(|e| !e.is_empty()).unwrap_or("AWS"))
                    @if let Some(r) = v.region.as_deref().filter(|r| !r.is_empty()) { " · " (r) }
                    @if let Some(x) = v.prefix.as_deref().filter(|x| !x.is_empty()) { " · prefix " code { (x) } }
                }),
                ("Keys", html! {
                    @if v.access_key.is_some() && v.secret_set { "Stored" } @else { span.muted { "Not set" } }
                    @if ro { " " span.tag.tone-info { "set by environment" } }
                }),
                ("Last copy", html! {
                    @match &v.last_ok {
                        Some(t) => { span.tag.tone-good { (icon("task")) (t.get(..16).unwrap_or(t).replace('T', " ")) " UTC" } @if let Some(n) = &v.last_objects { " " (n) " objects" } },
                        None => span.tag { "No copy yet" },
                    }
                    @if let Some(e) = &v.last_error { " " span.tag.tone-bad { (icon("alert")) "Last error" } " " (e) }
                }),
            ], (!ro).then_some(&Edit {
                dialog: ActionDialog {
                    id: "s3-edit",
                    icon: "edit",
                    label: "Edit the S3 copy",
                    action: "/settings/storage/s3",
                    submit: "Save",
                    note: html! { "Copied hourly: every closed day of events, and a daily snapshot of the metadata." },
                    open: v.failed == Some(StorageForm::S3),
                },
                fields: html! {
                    @if v.failed == Some(StorageForm::S3) { @if let Some(e) = &v.error { p.alert role="alert" { (e) } } }
                    div.form-grid {
                        label.field { "Bucket" input type="text" name="bucket" value=[v.bucket.as_deref()] maxlength="63" required; }
                        label.field { "Region" input type="text" name="region" value=[v.region.as_deref()] placeholder="us-east-1" maxlength="40"; }
                        label.field { "Endpoint" input type="url" name="endpoint" value=[v.endpoint.as_deref()] placeholder="AWS: empty · R2, MinIO, Garage: https://…" maxlength="200"; small { "Empty for AWS." } }
                        label.field { "Prefix" input type="text" name="prefix" value=[v.prefix.as_deref()] placeholder="openlens" maxlength="100"; }
                        label.field { "Access key" input type="text" name="access_key" value=[v.access_key.as_deref()] maxlength="200" autocomplete="off" required; }
                        label.field { "Secret key" input type="password" name="secret" placeholder=(if v.secret_set { "stored · leave empty to keep" } else { "" }) maxlength="200" autocomplete="new-password"; small { "Stored sealed and never shown again." } }
                    }
                },
                more: html! {
                    @if v.bucket.is_some() { button.btn.ghost type="submit" name="action" value="remove" formnovalidate { "Remove" } }
                },
            })))
            @if ro { p.small { "The " code { "OPENLENS_S3_*" } " variables win; change them where the server runs." } }
            @if v.secret_set && !v.secret_ok && !ro { p.alert role="alert" { "The stored secret can't be opened (the server's secret key changed, or the store was restored): enter it again." } }
            // Test reads what is saved.
            @if v.bucket.is_some() {
                form.inline method="post" action="/settings/storage/s3" { button.btn type="submit" name="action" value="test" { "Test the connection" } }
            }
            (summary_card("cold", "layers", "Cold tier: old days on S3 only", &[
                ("State", html! {
                    @if v.cold_on { span.tag.tone-warn { "on" } " Days older than 120 days live on S3 only" } @else { span.tag { "off" } " Every day stays on the disk" }
                    @if v.cold_from_env { " " span.tag.tone-info { "set by environment" } }
                }),
            ], (!v.cold_from_env).then_some(&Edit {
                dialog: ActionDialog {
                    id: "cold-edit",
                    icon: "edit",
                    label: "Edit the cold tier",
                    action: "/settings/storage/cold",
                    submit: "Save",
                    note: html! {},
                    // Its save cannot fail but for the environment, and
                    // then there is no dialog.
                    open: false,
                },
                fields: html! {
                    p.small { "When on, event days older than 120 days leave the disk once S3 holds every file of them, checked. S3 then becomes their " strong { "only" } " copy (D-031). OpenLens first reads the bucket's lifecycle rules and moves nothing if one expires objects or moves the events to Glacier or Deep Archive in under 400 days, or if they cannot be read." }
                    label.switch {
                        input type="checkbox" role="switch" name="on" checked[v.cold_on];
                        span { b { "Move days older than 120 days to S3 and remove them from the disk" } small { "S3 becomes their only copy." } }
                    }
                },
                more: html! {},
            })))
            @if let Some(b) = &v.cold_blocked { p.alert role="alert" { "Nothing moves: " (b) "." } }
            @if v.bucket.is_some() { (crate::s3_holdings::card(&v.s3, v.cold_days, v.cold_on)) }
            (summary_card("backups", "clock", "Backups", &[
                ("When", html! {
                    @match v.plan.schedule.as_str() {
                        "daily" => { "Every day at " (format!("{:02}:00", v.plan.hour)) " UTC" },
                        "weekly" => { "Every " (day.get(usize::from(v.plan.weekday).saturating_sub(1)).copied().unwrap_or("week")) " at " (format!("{:02}:00", v.plan.hour)) " UTC" },
                        _ => span.muted { "Off" },
                    }
                }),
                ("Keep", html! { (v.plan.keep) " copies" }),
                ("Folder", html! { code { (folder) } @if v.plan.to_s3 { " · also to S3" } }),
            ], Some(&Edit {
                dialog: ActionDialog {
                    id: "backups-edit",
                    icon: "edit",
                    label: "Edit the backups",
                    action: "/settings/storage/backups",
                    submit: "Save",
                    note: html! { "Each copy is consistent while the server runs and takes as much room as the data. Failures are emailed to admins when SMTP is set." },
                    open: v.failed == Some(StorageForm::Backups),
                },
                fields: html! {
                    @if v.failed == Some(StorageForm::Backups) { @if let Some(e) = &v.error { p.alert role="alert" { (e) } } }
                    div.form-grid {
                        label.field { "When"
                            select name="schedule" {
                                @for (k, l) in [("off", "Off"), ("daily", "Every day"), ("weekly", "Every week")] {
                                    option value=(k) selected[v.plan.schedule == k] { (l) }
                                }
                            }
                        }
                        label.field { "At (UTC)" select name="hour" { @for h in 0u8..24 { option value=(h) selected[v.plan.hour == h] { (format!("{h:02}:00")) } } } }
                        label.field { "On (weekly)" select name="weekday" { @for (i, d) in day.iter().enumerate() { option value=(i + 1) selected[usize::from(v.plan.weekday) == i + 1] { (d) } } } }
                        label.field { "Keep" input type="number" name="keep" min="1" max="60" value=(v.plan.keep); small { "Copies, the oldest removed first." } }
                        label.field { "Folder" input type="text" name="dir" value=(v.plan.dir) placeholder=(folder) maxlength="300"; small { "Empty: " code { (folder) } "." } }
                    }
                    label.switch {
                        input type="checkbox" role="switch" name="to_s3" checked[v.plan.to_s3];
                        span { b { "Also to S3 (.tar.gz)" } small { "Uses the S3 copy's bucket." } }
                    }
                },
                more: html! {},
            })))
            div.actions.backup-actions {
                form.inline method="post" action="/settings/storage/backups/run" {
                    button type="submit" disabled[v.running] { (if v.running { "Backing up…" } else { "Back up now" }) }
                }
                @if v.has_latest { a.btn href="/settings/storage/backups/latest.tar.gz" { (icon("down")) "Download the latest" } }
            }
            @if !v.history.is_empty() {
                (crate::tables::TableCard {
                    label: "Backup runs",
                    head: html! { h2 { (icon("clock")) "Backup runs" } },
                    cols: &[
                        crate::tables::Col::Shown("When (UTC)"), crate::tables::Col::Signal("Result"),
                        crate::tables::Col::Num("Size"), crate::tables::Col::Num("Files"),
                        crate::tables::Col::Num("Took"), crate::tables::Col::Shown("Where"),
                    ],
                    body: html! { @for r in &v.history {
                        tr {
                            td.when { (r.at.get(..16).unwrap_or(&r.at).replace('T', " ")) " " span.muted { (r.how) } }
                            td { @if r.ok { span.tag.tone-good { (icon("task")) "ok" } } @else { span.tag.tone-bad { (icon("alert")) "failed" } br; span.small { (r.error.as_deref().unwrap_or("")) } } }
                            td.num { (bytes(r.bytes)) }
                            td.num { (r.files) }
                            td.num { (duration(r.secs)) }
                            td.path { (shown_path(&r.dest, &v.data_dir)) @if let Some(k) = &r.s3 { br; "s3: " (k) } }
                        }
                    } },
                    foot: html! {},
                }
                .render())
            }
            section.card.wide {
                h2.coral { (icon("shield")) "Restore" }
                p { "Restoring replaces the data, so it is done with the server stopped. Below, " code { "<data>" } " is the data directory (" code { (dir) } ", " code { "OPENLENS_DATA_DIR" } " where the server runs):" }
                pre.snippet { code { "# stop OpenLens, then
mv <data> <data>.old
cp -a <backups>/<copy> <data>
# start OpenLens" } }
                p.muted.small { code { "<backups>" } " is the backup folder (" code { (folder) } "). From S3: download " code { "backups/<copy>.tar.gz" } ", " code { "tar xzf" } " it and use the folder inside. S3 secrets are not in backups: enter them again after a restore." }
            }
        },
    )
}
