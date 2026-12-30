//! The Audit log of the administration (#230, #1430): who changed what, by
//! day, in sentences.

use chrono::{DateTime, NaiveDate, Utc};
use openlens_engine::commands::audit::{Actor, ActorKind, Entry};

use super::*;
use crate::audit_words::sentence;
use crate::setting_line::card_head;

const PAGE: &str = "/audit";

/// What the page is asked to show.
#[derive(Debug, Clone, Default)]
pub struct AuditFilters {
    /// In the code, the detail, the project, or who did it.
    pub text: String,
    /// One project's id.
    pub project: String,
    /// A part of a name, an email or a token's label.
    pub actor: String,
}

impl AuditFilters {
    fn any(&self) -> bool {
        !(self.text.is_empty() && self.project.is_empty() && self.actor.is_empty())
    }

    /// `path` with these filters.
    fn href(&self, path: &str) -> String {
        let of = |(k, v): (&str, &String)| (!v.is_empty()).then(|| format!("{k}={}", url_enc(v)));
        let kept: Vec<String> = [
            ("text", &self.text),
            ("project", &self.project),
            ("actor", &self.actor),
        ]
        .into_iter()
        .filter_map(of)
        .collect();
        if kept.is_empty() {
            path.to_owned()
        } else {
            format!("{path}?{}", kept.join("&"))
        }
    }
}

/// What follows the entries shown.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum AuditMore {
    /// Nothing.
    No,
    /// As many as this on the same page.
    Limit(usize),
    /// The page after this entry: this one is full.
    Before(i64),
}

/// The Audit log page.
pub struct AuditView {
    /// The entries, newest first.
    pub entries: Vec<Entry>,
    /// What was asked.
    pub filters: AuditFilters,
    /// Every project: its id and its name.
    pub projects: Vec<(String, String)>,
    /// Everyone in the team: their email and their name.
    pub people: Vec<(String, String)>,
    /// What *Show more* leads to.
    pub more: AuditMore,
    /// The reader's time zone.
    pub tz: String,
}

/// Who did it, and whose token it is.
fn who(a: &Actor) -> (String, Option<String>) {
    let name = match (a.kind, a.name.as_str()) {
        (ActorKind::Token, "admin token") if a.owner.is_none() => "The admin token".to_owned(),
        (ActorKind::Server, _) => "OpenLens itself".to_owned(),
        (ActorKind::Unknown, _) => "Somebody not signed in".to_owned(),
        (ActorKind::Person, "owner") => "The owner".to_owned(),
        (_, name) => name.to_owned(),
    };
    (name, a.owner.as_ref().map(|o| format!("Token of {o}")))
}

/// "Today", "Yesterday", "27 December", with the year when it is another.
fn day_words(day: NaiveDate, today: NaiveDate) -> String {
    use chrono::Datelike;
    if day == today {
        "Today".to_owned()
    } else if today.pred_opt() == Some(day) {
        "Yesterday".to_owned()
    } else if day.year() == today.year() {
        day.format("%-d %B").to_string()
    } else {
        day.format("%-d %B %Y").to_string()
    }
}

fn entry(v: &AuditView, e: &Entry, time: &str) -> Markup {
    let (name, owner) = who(&e.by);
    html! {
        li #{ "e-" (e.id) } {
            span.aud-time { (time) }
            span.aud-who { strong { (name) } @if let Some(o) = owner { br; span.muted.small { (o) } } }
            span.aud-what { (sentence(&e.action, &e.detail)) }
            span.aud-where.muted {
                @match &e.project {
                    None => "Every project",
                    Some(id) => (v.projects.iter().find(|p| &p.0 == id).map_or(id, |p| &p.1)),
                }
            }
        }
    }
}

/// The entries under the day they happened, in the reader's zone.
fn days(v: &AuditView, now: DateTime<Utc>) -> Markup {
    let zone: chrono_tz::Tz = v.tz.parse().unwrap_or(chrono_tz::UTC);
    let today = now.with_timezone(&zone).date_naive();
    let mut days: Vec<(Option<NaiveDate>, Vec<Markup>)> = Vec::new();
    for e in &v.entries {
        let at = DateTime::from_timestamp(e.at, 0).map(|t| t.with_timezone(&zone));
        let time = at.map(|t| t.format("%H:%M").to_string());
        let line = entry(v, e, &time.unwrap_or_default());
        let day = at.map(|t| t.date_naive());
        match days.last_mut() {
            Some((last, lines)) if *last == day => lines.push(line),
            _ => days.push((day, vec![line])),
        }
    }
    html! {
        @for (day, lines) in &days {
            h3 { (day.map_or_else(|| "Day not known".to_owned(), |d| day_words(d, today))) }
            ul.audit-day { @for l in lines { (l) } }
        }
    }
}

/// A list to choose from; what was asked stays, also when it is not in it.
fn choice(name: &str, label: &str, all: &str, list: &[(String, String)], now: &str) -> Markup {
    let known = now.is_empty() || list.iter().any(|(v, _)| v == now);
    html! {
        select name=(name) aria-label=(label) {
            option value="" selected[now.is_empty()] { (all) }
            @if !known { option value=(now) selected { (now) } }
            @for (v, words) in list { option value=(v) selected[v == now] { (words) } }
        }
    }
}

/// The audit log (#230): who changed what, newest first.
pub fn audit(v: &AuditView) -> Markup {
    let f = &v.filters;
    let more = match v.more {
        AuditMore::No => None,
        AuditMore::Limit(n) => Some(format!("limit={n}")),
        AuditMore::Before(id) => Some(format!("before={id}")),
    };
    let more = more.map(|m| {
        let page = f.href(PAGE);
        let sep = if page.contains('?') { '&' } else { '?' };
        // On the same page, the reader goes on from the last entry read.
        let at = match (v.more, v.entries.last()) {
            (AuditMore::Limit(_), Some(e)) => format!("#e-{}", e.id),
            _ => String::new(),
        };
        format!("{page}{sep}{m}{at}")
    });
    layout(
        "Audit log",
        None,
        html! {
            (crate::page_head::admin_head(html! { "Everything that people and agents changed here. What an agent did carries the name of its token." }, html! { "Nobody can change or delete it" }, html! {}))
            section.card.wide aria-labelledby="audit-h" {
                (card_head("audit-h", "Who changed what", Some(html! { "Accounts, keys, settings, flags, surveys, rules, goals, storage, exports and erasures." }), html! {
                    a.btn.ghost.sm href=(f.href("/audit.csv")) { (icon("download")) "Export" }
                }))
                form.search-row method="get" action=(PAGE) role="search" data-autosubmit {
                    input type="search" name="text" value=(f.text) aria-label="Find a person or an action" placeholder="Find a person or an action" maxlength="200";
                    (choice("project", "Project", "Every project", &v.projects, &f.project))
                    (choice("actor", "Person", "Everyone", &v.people, &f.actor))
                    button.btn type="submit" { "Show" }
                }
                @if !v.entries.is_empty() { (days(v, Utc::now())) }
                @else if f.any() { p { "Nothing found. " a href=(PAGE) { "Show the whole log" } } }
                @else { p.muted { "Nothing yet. What people and agents change shows here as it happens." } }
                @if let Some(href) = more { p { a.btn href=(href) { "Show more" } } }
            }
        },
    )
}

#[cfg(test)]
#[path = "admin_audit_tests.rs"]
mod tests;
