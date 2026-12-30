//! Status announcements on the Uptime page, and the page that writes,
//! updates and closes them (#562). Every posted text is shown as text:
//! maud escapes it, and only `http(s)://` words become links.

use super::*;

/// One announcement as shown (times already in the reader's zone).
#[derive(Debug, Clone, Default)]
pub struct NoticeRow {
    /// Id.
    pub id: i64,
    /// Title.
    pub title: String,
    /// Body, plain text.
    pub body: String,
    /// `information`, `degraded`, `outage` or `resolved`.
    pub level: String,
    /// Components, comma-separated.
    pub components: String,
    /// Start.
    pub start: String,
    /// End, if any.
    pub end: Option<String>,
    /// Pinned at the top.
    pub pinned: bool,
    /// Started and not ended.
    pub active: bool,
    /// Follows an incident.
    pub incident: Option<i64>,
    /// Its updates, oldest first: (time, state, text).
    pub updates: Vec<(String, String, String)>,
}

/// Something proposed about an incident.
#[derive(Debug, Clone)]
pub struct OfferRow {
    /// `write_update` or `mark_resolved`.
    pub kind: &'static str,
    /// The incident id.
    pub incident: i64,
    /// What happened (its cause).
    pub what: String,
    /// When it started.
    pub since: String,
    /// The announcement to resolve.
    pub announcement: Option<i64>,
}

/// The announcements part of the Uptime page.
#[derive(Debug, Clone, Default)]
pub struct NoticesView {
    /// Newest first.
    pub items: Vec<NoticeRow>,
    /// Proposals on recent incidents.
    pub offers: Vec<OfferRow>,
    /// Announcements also go to the alert channels.
    pub send: bool,
}

fn level_class(level: &str) -> &'static str {
    match level {
        "outage" => "bad",
        "degraded" => "warn",
        "resolved" => "good",
        _ => "info",
    }
}

/// Plain text, with `http(s)://` words as links (escaped like the rest).
pub fn linked(text: &str) -> Markup {
    html! {
        @for piece in text.split_inclusive(char::is_whitespace) {
            @let word = piece.trim_end();
            @let space = piece.get(word.len()..).unwrap_or("");
            @let url = word.trim_end_matches(['.', ',', ')', ';', ':', '!', '?']);
            @let rest = word.get(url.len()..).unwrap_or("");
            @if (url.starts_with("https://") || url.starts_with("http://")) && url.len() > 8 && !url.contains(['"', '<', '>', '\\']) {
                a href=(url) rel="nofollow noopener noreferrer" { (url) } (rest) (space)
            } @else {
                (piece)
            }
        }
    }
}

fn notice(p: &ProjectInfo<'_>, n: &NoticeRow, admin: bool) -> Markup {
    let base = format!("/p/{}/uptime/announcements/{}", p.id, n.id);
    html! {
        li id={ "a" (n.id) } {
            div.notice-head {
                span class={ "tag tone-" (level_class(&n.level)) } { (n.level) }
                @if n.pinned { span.tag.tone-accent { "pinned" } }
                strong { (n.title) }
                span.muted.small { (n.components) " · " (n.start) @if let Some(e) = &n.end { " → " (e) } @else { " → ongoing" } }
            }
            @if !n.body.is_empty() { p.comment-body { (linked(&n.body)) } }
            @if !n.updates.is_empty() {
                ol.notice-updates { @for (t, state, text) in &n.updates {
                    li { strong { (state) } span.muted { " · " (t) } " — " span.comment-body { (linked(text)) } }
                } }
            }
            @if admin {
                div.row-actions {
                    a.btn.sm href=(base) { "Edit or write an update" }
                    @if n.active && n.level != "resolved" {
                        form method="post" action={ (base) "/close" } {
                            button.btn.sm type="submit" { (if n.level == "information" { "End it" } else { "Mark resolved" }) }
                        }
                    }
                }
            }
        }
    }
}

/// What an admin may tell the users about recent incidents: an update to
/// write, or an announcement to close. Nothing for a reader.
pub(crate) fn offers(p: &ProjectInfo<'_>, v: &NoticesView) -> Markup {
    let base = format!("/p/{}/uptime/announcements", p.id);
    html! {
        @if crate::shell::viewer_is_admin() && !v.offers.is_empty() {
            ul.notice-list.offers { @for o in &v.offers {
                li { div.notice-head {
                    strong { (o.what) } span.muted.small { "since " (o.since) }
                    @if o.kind == "write_update" {
                        a.btn.sm href={ (base) "/new?incident=" (o.incident) } { "Tell your users" }
                    } @else if let Some(a) = o.announcement {
                        span.muted.small { "The app answers again. The announcement is still open." }
                        form method="post" action={ (base) "/" (a) "/close" } {
                            button.btn.sm type="submit" { "Mark resolved" }
                        }
                    }
                } }
            } }
        }
    }
}

/// The announcements section of the Uptime page: what the team posted
/// (90 days) and the sending switch.
pub fn notices(p: &ProjectInfo<'_>, v: &NoticesView) -> Markup {
    let admin = crate::shell::viewer_is_admin();
    let base = format!("/p/{}/uptime/announcements", p.id);
    html! {
        section.card.table-card.wide #announcements {
            h2 { "Announcements, last 90 days" }
            @if v.items.is_empty() { p.muted.pad { "None. An announcement tells users what is going on: a slowdown, an outage and its updates, a maintenance." } }
            @else {
                ul.notice-list { @for n in &v.items { (notice(p, n, admin)) } }
            }
            @if admin {
                div.form-foot.pad {
                    a.btn.primary href={ (base) "/new" } { (icon("plus")) "Write an announcement" }
                    form method="post" action={ (base) "/send" } {
                        input type="hidden" name="send" value=(if v.send { "off" } else { "on" });
                        button.btn.ghost type="submit" { (if v.send { "Stop sending them" } else { "Send them too" }) }
                    }
                    p { "Sent to the alert channels: " strong { (if v.send { "yes" } else { "no" }) } }
                }
            }
        }
    }
}

/// The form of an announcement: new (with an incident to follow, maybe)
/// or one to edit, with its update and close forms.
#[derive(Debug, Clone, Default)]
pub struct NoticeForm {
    /// The announcement edited; `None` for a new one.
    pub id: Option<i64>,
    /// The incident it follows, if any.
    pub incident: Option<i64>,
    /// What that incident is.
    pub incident_text: Option<String>,
    /// Title.
    pub title: String,
    /// Body.
    pub body: String,
    /// Level.
    pub level: String,
    /// Components, comma-separated.
    pub components: String,
    /// Start (`YYYY-MM-DDTHH:MM`, the reader's zone), empty for now.
    pub start: String,
    /// End, the same way, empty for none.
    pub end: String,
    /// Pinned.
    pub pinned: bool,
    /// The edited one's updates, oldest first: (time, state, text).
    pub updates: Vec<(String, String, String)>,
    /// Still showing (an edited one).
    pub active: bool,
    /// Why the last post was refused.
    pub error: Option<String>,
    /// `?confirm=delete`: the deletion's dialog is open (#681).
    pub confirm: Option<Confirm>,
}

/// The word typed to confirm deleting an announcement (its title can run
/// to 200 characters).
pub const NOTICE_DELETE_WORD: &str = "delete";

/// What deleting an announcement does.
const GONE: &str = "It disappears from the Uptime page, the status page and its feed.";

/// The page that writes an announcement, or edits one, posts its
/// updates, closes and deletes it.
pub fn notice_page(p: &ProjectInfo<'_>, f: &NoticeForm) -> Markup {
    use crate::detail::{confirm_dialog, confirm_href, typed_form};
    let base = format!("/p/{}/uptime/announcements", p.id);
    let action =
        f.id.map_or_else(|| base.clone(), |id| format!("{base}/{id}"));
    let levels = openlens_engine::commands::announcements::LEVELS;
    let states = openlens_engine::commands::announcements::STATES;
    layout(
        "Uptime",
        Some(p),
        html! {
            div.heading { div {
                h1 { @if f.id.is_some() { "Announcement" } @else { "New announcement" } }
                p.muted { a href={ "/p/" (p.id) "/uptime" } { "← Uptime" } " · shown on the Uptime page and the status page; plain text, links are kept." }
            } }
            @if let Some(e) = &f.error { p.alert role="alert" { (e) } }
            @if let Some(t) = &f.incident_text { p { "Follows the incident: " strong { (t) } } }
            @if f.id.is_some() {
                section.card.wide {
                    h2 { (icon("clock")) "Updates" }
                    @if f.updates.is_empty() { p.muted.small { "No update yet." } } @else {
                        ol.notice-updates { @for (t, state, text) in &f.updates {
                            li { strong { (state) } span.muted { " · " (t) } " — " span.comment-body { (linked(text)) } }
                        } }
                    }
                    (crate::components::action_dialog(
                        &crate::components::ActionDialog {
                            id: "write-update",
                            icon: "plus",
                            label: "Write an update",
                            action: &format!("{action}/updates"),
                            submit: "Post the update",
                            note: html! {},
                            open: false,
                        },
                        html! {
                            div.form-grid {
                                label.field { "State"
                                    select name="state" { @for s in states { option value=(s) { (s) } } }
                                    small { "A resolved update also marks the announcement resolved and ends it." }
                                }
                                label.field.wide { "What is happening"
                                    textarea name="body" rows="4" required maxlength="4000" {}
                                    small { "Plain text; links are kept." }
                                }
                            }
                        },
                    ))
                }
            }
            form.card.form-card.wide method="post" action=(action) {
                @if f.id.is_some() { h2 { (icon("gear")) "Edit" } }
                @if let Some(i) = f.incident { input type="hidden" name="incident" value=(i); }
                div.form-grid {
                    label.field.wide { "Title"
                        input type="text" name="title" value=(f.title) required maxlength="200" placeholder="Slower exports this afternoon";
                    }
                    label.field.wide { "Text"
                        textarea name="body" rows="5" maxlength="4000" { (f.body) }
                        small { "Plain text, up to 4,000 characters; links are kept." }
                    }
                    label.field { "Level"
                        select name="level" { @for l in levels { option value=(l) selected[l == f.level] { (l) } } }
                    }
                    @if f.id.is_none() && f.incident.is_some() {
                        label.field { "First update"
                            select name="state" { @for s in states { option value=(s) { (s) } } }
                        }
                    }
                    label.field { "Components"
                        input type="text" name="components" value=(f.components) maxlength="400" placeholder="production";
                        small { "production or environment names, comma-separated." }
                    }
                    label.field { "Start"
                        input type="datetime-local" name="start" value=(f.start);
                        small { "In your time zone. Empty: now." }
                    }
                    label.field { "End"
                        input type="datetime-local" name="end" value=(f.end);
                        small { "Empty: until it is closed." }
                    }
                }
                label.check { input type="checkbox" name="pinned" checked[f.pinned]; " Pin it at the top (information only; unpins the others)" }
                div.form-foot { button.btn.primary type="submit" { (if f.id.is_some() { "Save" } else { "Post" }) } }
            }
            @if let Some(id) = f.id {
                section.card.danger.wide {
                    h2 { (icon("alert")) "Close or delete" }
                    @if f.active {
                        form.item method="post" action={ (base) "/" (id) "/close" } {
                            label.field { "Closing word (optional)"
                                input type="text" name="body" maxlength="4000" placeholder="Fixed: exports are back to normal.";
                            }
                            button.btn type="submit" { "Mark resolved" }
                        }
                    }
                    div.item {
                        div { strong { "Delete it" } p.muted.small { (GONE) } }
                        a.btn.danger-btn href=(confirm_href(&action, Confirm::Delete)) { "Delete…" }
                    }
                }
                @if f.confirm == Some(Confirm::Delete) {
                    (confirm_dialog(&format!("Delete the announcement {}?", f.title), html! { (GONE) },
                        typed_form(&format!("{action}/delete"), NOTICE_DELETE_WORD, "Delete forever", &action)))
                }
            }
        },
    )
}
