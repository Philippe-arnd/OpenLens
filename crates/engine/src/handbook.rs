//! The product handbook (#1081, D-174): the whole product in one read,
//! written from the feature map and what OpenLens knows of each feature.
//! Per feature, grouped by area: its purpose, owner, the outcomes it
//! serves, its stage, expected use and the users' words, its targets, its
//! health in numbers (`features.health`, as the feature page says it),
//! the open finding on it in its author's words (#1148, D-212),
//! the latest releases that touched its code and the tickets that name it,
//! and its pages, its goals, the decisions that wait on it and who uses and
//! finishes it on Home (#1442).
//!
//! Every feature's health is read by the host in the background, two at
//! a time, and kept for an hour ([`read_health`]): the handbook answers at
//! once with the rest and says when the numbers were read, or that they
//! are being read. Feedback is counts and the mean rating only, never the
//! texts, whoever reads it (D-116).
//!
//! An `owner` names a team member by their email, or by a display name
//! exactly one member holds (case aside). The handbook shows the member's
//! display name, never their email address, and says why an owner is not
//! routed: no such member, several, disabled, or not on the project.
//!
//! The page and the Markdown are both written from one [`Handbook`].

mod facts;
pub use facts::{Used, Uses, goals_words, use_words, waiting_words, without_owner_words};

use std::collections::BTreeMap;
use std::fmt::Write as _;

use chrono::{DateTime, Utc};
use openlens_featuremap::{Feature, FeatureMap, Targets};
use openlens_meta::User;
use serde::Serialize;

use crate::analysed::Noted;
use crate::app_text::inert;
use crate::brief::GoalLine;
use crate::commands::tickets::Ticket;
use crate::commands::{Caller, Command, Host};
use crate::feature_health::{FeatureHealth, TargetCheck, targets};

/// Features whose health is read at once.
pub const READ_AT_ONCE: usize = 2;
/// The latest releases listed per feature.
pub const MAX_RELEASES: usize = 3;
/// The latest tickets listed per feature.
pub const MAX_TICKETS: usize = 5;
/// The longest purpose kept, in characters.
const MAX_PURPOSE: usize = 300;

/// A feature's health as the handbook keeps it.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct HealthBrief {
    /// One sentence: who uses it, and how it does against its targets.
    pub summary: String,
    /// People who used it, last 30 days.
    pub users: i64,
    /// People who used the app.
    pub active: i64,
    /// Its tasks: sessions that completed it and sessions that used it.
    pub completion: Option<(i64, i64)>,
    /// Feedback: answers and their mean rating. Never the texts.
    pub feedback: Option<(i64, Option<f64>)>,
    /// Its targets, each met, missed or unchecked (D-173).
    pub targets: Vec<TargetCheck>,
}

impl HealthBrief {
    /// The brief of `h`.
    #[must_use]
    pub fn of(h: &FeatureHealth) -> Self {
        Self {
            summary: h.summary.clone(),
            users: h.measures.use_.users,
            active: h.measures.use_.active,
            completion: h
                .measures
                .completion
                .as_ref()
                .map(|c| (c.completed, c.sessions)),
            feedback: h.measures.feedback.as_ref().map(|s| (s.total, s.mean)),
            targets: h.targets.clone(),
        }
    }
}

/// Every feature's health, as read for map `version`.
#[derive(Debug, Clone)]
pub struct Read {
    /// When it was read.
    pub at: DateTime<Utc>,
    /// The map version it was read with.
    pub version: i64,
    /// Per feature key; a feature missing could not be read.
    pub features: BTreeMap<String, HealthBrief>,
    /// Who uses and finishes each feature, from the board of Home; none when
    /// it could not be read.
    pub uses: Option<Uses>,
}

/// Every feature's health in `environment`, as `features.health` judges
/// it, [`READ_AT_ONCE`] at a time: what the host keeps for the handbook.
/// The caller reads no feedback text.
pub async fn read_health<H: Host>(
    host: &H,
    project: &str,
    environment: &str,
    map: &FeatureMap,
    version: i64,
) -> Read {
    use crate::commands::features::{Health, HealthInput};
    let caller = Caller::default();
    // The board of Home, which the host keeps: the same numbers.
    let home = crate::Filters {
        environment: environment.to_owned(),
        window: crate::Window::DEFAULT_PAGE,
        ..crate::Filters::default()
    };
    let board = Box::pin(host.board(project, &home, Some((map, version)))).await;
    let uses = board.ok().map(|b| Uses::of(&b, map));
    let mut features = BTreeMap::new();
    for chunk in map.features.chunks(READ_AT_ONCE) {
        let runs: Vec<_> = chunk
            .iter()
            .map(|f| {
                let input = HealthInput {
                    project: project.to_owned(),
                    key: f.key.clone(),
                    environment: Some(environment.to_owned()),
                };
                Health::run(host, &caller, input)
            })
            .collect();
        for (f, h) in chunk.iter().zip(futures::future::join_all(runs).await) {
            if let Ok(h) = h {
                features.insert(f.key.clone(), HealthBrief::of(&h));
            }
        }
    }
    Read {
        at: Utc::now(),
        version,
        features,
        uses,
    }
}

/// How a feature's `owner` maps to a team member.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct Owner {
    /// As the map writes it.
    pub written: String,
    /// The team member's display name, when routed (`a team member`
    /// without one): never their email address.
    pub member: Option<String>,
    /// Why it is not routed, when it is not.
    pub not_routed: Option<&'static str>,
}

impl Owner {
    /// Who it is, in words, and why it is not routed. An address the map
    /// writes is never in them: the page and the Markdown go further than
    /// the map does.
    #[must_use]
    pub fn words(&self) -> String {
        let who = match &self.member {
            Some(member) => member.as_str(),
            None if self.written.contains('@') => "An email address in the map",
            None => self.written.as_str(),
        };
        self.not_routed.map_or_else(
            || who.to_owned(),
            |why| format!("{who} (not routed: {why})"),
        )
    }
}

/// Whether `u` may see `project`.
fn sees(u: &User, project: &str) -> bool {
    u.projects
        .as_ref()
        .is_none_or(|p| p.iter().any(|x| x == project))
}

/// The team member `written` names in `project`: their email, else a
/// display name exactly one member holds, case aside.
///
/// # Errors
/// Why it names no one member who can see the project.
pub fn member<'a>(
    written: &str,
    users: &'a [User],
    project: &str,
) -> Result<&'a User, &'static str> {
    let w = written.trim().to_lowercase();
    let by_email: Vec<&User> = users.iter().filter(|u| u.email == w).collect();
    let found = if by_email.is_empty() {
        users
            .iter()
            .filter(|u| {
                u.name
                    .as_deref()
                    .is_some_and(|n| n.trim().to_lowercase() == w)
            })
            .collect()
    } else {
        by_email
    };
    match found.as_slice() {
        [] => Err("no team member has this email or display name"),
        [u] if u.disabled => Err("this team member is disabled"),
        [u] if !sees(u, project) => Err("this team member cannot see the project"),
        [u] => Ok(*u),
        _ => Err("several team members have this display name"),
    }
}

/// What a team member is called: their display name, `a team member`
/// without one or when it is an address. Never their email.
#[must_use]
pub fn display(u: &User) -> String {
    u.name
        .clone()
        .filter(|n| !n.trim().is_empty() && !n.contains('@'))
        .unwrap_or_else(|| "a team member".to_owned())
}

/// [`member`], as the handbook shows it.
#[must_use]
pub fn owner_of(written: &str, users: &[User], project: &str) -> Owner {
    let (member, not_routed) = match member(written, users, project) {
        Ok(u) => (Some(display(u)), None),
        Err(why) => (None, Some(why)),
    };
    Owner {
        written: written.trim().to_owned(),
        member,
        not_routed,
    }
}

/// A ticket that names a feature.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct TicketLine {
    /// Its title.
    pub title: String,
    /// `open`, `closed` or `shipped`.
    pub state: &'static str,
    /// What was learned: the conclusion of the finding on it (`improved`,
    /// `worse`, `no change`…), once there is one.
    pub learned: Option<String>,
    /// The issue's address, when filed.
    pub url: Option<String>,
}

/// Whether ticket `t` names one of `keys` in its metric or subject
/// (`success:<key>`, `feature_adoption:<key>`, `<kind>:<key>`).
fn names(t: &Ticket, keys: &[&str]) -> bool {
    let tail = |s: &str| s.rsplit_once(':').map_or(s, |(_, k)| k).to_owned();
    keys.iter().any(|k| {
        t.metric.as_deref().is_some_and(|m| tail(m) == *k)
            || t.subject == *k
            || tail(&t.subject) == *k
    })
}

/// The latest tickets naming `f` (or a former key), newest first.
pub(crate) fn tickets_of(f: &Feature, tickets: &[Ticket]) -> Vec<TicketLine> {
    let keys: Vec<&str> = std::iter::once(f.key.as_str())
        .chain(f.renamed_from.iter().map(String::as_str))
        .collect();
    tickets
        .iter()
        .rev()
        .filter(|t| names(t, &keys))
        .take(MAX_TICKETS)
        .map(|t| TicketLine {
            title: one_line(&t.title, 120),
            state: match (&t.closed, &t.shipped_in) {
                (None, _) => "open",
                (Some(_), Some(_)) => "shipped",
                (Some(_), None) => "closed",
            },
            learned: t.outcome.as_ref().map(|(o, _)| crate::findings::words(o)),
            url: t.issue.as_ref().map(|(_, u)| u.clone()),
        })
        .collect()
}

/// `s` on one line, at most `max` characters.
pub(crate) fn one_line(s: &str, max: usize) -> String {
    let s = s.split_whitespace().collect::<Vec<_>>().join(" ");
    if s.chars().count() > max {
        let mut cut: String = s.chars().take(max - 1).collect();
        cut.push('…');
        cut
    } else {
        s
    }
}

/// One feature in the handbook.
#[derive(Debug, Clone, Serialize)]
pub struct Entry {
    /// Its key.
    pub key: String,
    /// Its name.
    pub name: String,
    /// What it is for.
    pub purpose: Option<String>,
    /// Who owns it, and whether that maps to a team member.
    pub owner: Option<Owner>,
    /// What a routed owner hears (#1113, D-206): `gets the digest first`
    /// when they are a recipient of the weekly digest, else `named in
    /// alerts only`.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub owner_news: Option<&'static str>,
    /// The app outcomes it serves (D-171), with their names.
    pub outcomes: Vec<crate::outcomes::Named>,
    /// `beta`, `live` or `retiring` (D-172).
    pub stage: String,
    /// How often it should serve its users (D-172).
    pub cadence: Option<String>,
    /// What its users call it (D-172).
    pub says: Vec<String>,
    /// The pages it is on, as the map writes them.
    pub routes: Vec<String>,
    /// The goals that name it and still run, 5 at most; none when they could
    /// not be read.
    pub goals: Option<Vec<GoalLine>>,
    /// The recommendations on it that wait for a decision; none when they
    /// could not be read.
    pub waiting: Option<usize>,
    /// Who uses and finishes it, as Home shows it, read with the health.
    #[serde(rename = "use")]
    pub usage: Option<Used>,
    /// Its success event.
    pub success: Option<String>,
    /// Its quality targets (D-173).
    #[serde(skip_serializing_if = "Targets::is_empty")]
    pub targets: Targets,
    /// Its health, once read; none while being read or when it could not
    /// be read ([`Handbook::health_read_at`] tells which).
    pub health: Option<HealthBrief>,
    /// The open finding on it, on production.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub finding: Option<Noted>,
    /// The latest releases that touched its code, with the files changed.
    pub releases: Vec<(String, i64)>,
    /// The latest tickets that name it.
    pub tickets: Vec<TicketLine>,
}

/// An area of the map and its features, in the map's order.
#[derive(Debug, Clone, Serialize)]
pub struct Area {
    /// Its name; none for the features without an area.
    pub name: Option<String>,
    /// Its features.
    pub features: Vec<Entry>,
}

/// The product handbook.
#[derive(Debug, Clone, Serialize)]
pub struct Handbook {
    /// The project.
    pub project: String,
    /// The environment the health is read in.
    pub environment: String,
    /// The map version it is written from.
    pub map_version: i64,
    /// Features in all.
    pub features: usize,
    /// Owners that map to a team member, and those that do not.
    pub owners_routed: usize,
    /// See [`Self::owners_routed`].
    pub owners_not_routed: usize,
    /// The features whose `owner` the map leaves empty. An owner who is no
    /// team member is one all the same: see [`Self::owners_not_routed`].
    pub without_owner: Vec<crate::outcomes::Named>,
    /// The period of each `use`, as Home names it, once read.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub use_period: Option<String>,
    /// When the numbers were read (RFC 3339); none while being read.
    pub health_read_at: Option<String>,
    /// What to know before reading it, in sentences.
    pub notes: Vec<String>,
    /// Those of the notes that only explain the page: nothing is missing and
    /// there is nothing to do.
    #[serde(skip)]
    pub asides: Vec<String>,
    /// The areas, in the map's order; the features without one last.
    pub areas: Vec<Area>,
    /// The same, in Markdown.
    pub markdown: String,
}

/// What the handbook is written from.
pub struct Sources<'a> {
    /// The project.
    pub project: &'a str,
    /// The environment.
    pub environment: &'a str,
    /// The map and its version.
    pub map: &'a FeatureMap,
    /// See [`Self::map`].
    pub version: i64,
    /// Every feature's health, once read.
    pub health: Option<&'a Read>,
    /// The project's goals that still run; none when they could not be read.
    pub goals: Option<&'a [crate::goals::Goal]>,
    /// The decisions that wait on each feature with some; none when they
    /// could not be read.
    pub waiting: Option<&'a BTreeMap<String, usize>>,
    /// The project's tickets, oldest first.
    pub tickets: &'a [Ticket],
    /// The open finding on each feature, or why they could not be read
    /// ([`crate::analysed::on_features`]).
    pub findings: &'a Result<BTreeMap<String, Noted>, String>,
    /// The recorded releases and the features they touched.
    pub history: &'a crate::inforce::History,
    /// The team.
    pub users: &'a [User],
    /// The recipients of the weekly digest; none when it is not sent.
    pub digest_to: &'a [String],
}

/// The handbook of `s`.
#[must_use]
pub fn build(s: &Sources<'_>) -> Handbook {
    let mut areas: Vec<Area> = Vec::new();
    let (mut routed, mut not_routed) = (0, 0);
    let mut without_owner = Vec::new();
    let uses = s.health.and_then(|r| r.uses.as_ref());
    for f in &s.map.features {
        let owner = f
            .owner
            .as_deref()
            .filter(|o| !o.trim().is_empty())
            .map(|o| owner_of(o, s.users, s.project));
        let owner_news = owner
            .as_ref()
            .and_then(|o| member(&o.written, s.users, s.project).ok())
            .map(|u| {
                if crate::owners::receives(u, s.digest_to) {
                    "gets the digest first"
                } else {
                    "named in alerts only"
                }
            });
        match &owner {
            Some(o) if o.member.is_some() => routed += 1,
            Some(_) => not_routed += 1,
            None => without_owner.push(crate::outcomes::Named {
                key: f.key.clone(),
                name: one_line(&f.name, 120),
            }),
        }
        let mut releases = crate::release_features::touched_by(s.history, &f.key, Some(f));
        releases.truncate(MAX_RELEASES);
        let entry = Entry {
            key: f.key.clone(),
            name: f.name.clone(),
            purpose: f
                .purpose
                .as_deref()
                .map(|p| one_line(p, MAX_PURPOSE))
                .filter(|p| !p.is_empty()),
            owner,
            owner_news,
            outcomes: crate::outcomes::of_feature(s.map, &f.key),
            stage: f.stage.clone().unwrap_or_else(|| "live".to_owned()),
            cadence: f.cadence.clone(),
            says: f.says.clone(),
            routes: f.entry.routes.clone(),
            goals: s.goals.map(|all| crate::brief::goals_of(f, all)),
            waiting: s.waiting.map(|n| n.get(&f.key).copied().unwrap_or(0)),
            usage: uses.and_then(|u| u.features.get(&f.key)).cloned(),
            success: f.success.clone(),
            targets: f.targets,
            health: s.health.and_then(|r| r.features.get(&f.key)).cloned(),
            finding: s
                .findings
                .as_ref()
                .ok()
                .and_then(|n| n.get(&f.key))
                .cloned(),
            releases,
            tickets: tickets_of(f, s.tickets),
        };
        match areas.iter_mut().find(|a| a.name == f.area) {
            Some(a) => a.features.push(entry),
            None => areas.push(Area {
                name: f.area.clone(),
                features: vec![entry],
            }),
        }
    }
    // The features without an area last.
    areas.sort_by_key(|a| a.name.is_none());
    let (mut notes, mut asides) = (Vec::new(), Vec::new());
    match s.health {
        None => notes.push(
            "The health numbers are being read in the background, two features at a time: reload in a minute."
                .to_owned(),
        ),
        Some(r) => asides.push(format!(
            "Health read {} UTC, as each feature's page says it; it is read again after an hour.",
            r.at.format("%Y-%m-%d %H:%M")
        )),
    }
    if let Some(p) = uses.and_then(|u| u.period.as_ref()) {
        asides.push(format!(
            "“Used by” covers the period of Home ({p}); the health covers the last 30 days."
        ));
    }
    if s.findings.is_err() {
        notes.push(format!("{}.", crate::analysed::UNREAD));
    }
    if s.goals.is_none() {
        notes.push("The goals could not be read now.".to_owned());
    }
    if s.waiting.is_none() {
        notes.push("What waits for a decision could not be read now.".to_owned());
    }
    if not_routed > 0 {
        notes.push(format!(
            "{not_routed} owner{} not routed to a team member: write a team member's email or display name in `owner`.",
            if not_routed == 1 { " is" } else { "s are" }
        ));
    }
    asides.push(
        "Tickets are listed under a feature when their metric or subject names it, so a list may be partial."
            .to_owned(),
    );
    notes.extend(asides.iter().cloned());
    let mut h = Handbook {
        project: s.project.to_owned(),
        environment: s.environment.to_owned(),
        map_version: s.version,
        features: s.map.features.len(),
        owners_routed: routed,
        owners_not_routed: not_routed,
        without_owner,
        use_period: uses.and_then(|u| u.period.clone()),
        health_read_at: s.health.map(|r| r.at.to_rfc3339()),
        notes,
        asides,
        areas,
        markdown: String::new(),
    };
    h.markdown = markdown(&h);
    h
}

/// The health of `e` in words, for the page and the Markdown.
#[must_use]
pub fn health_words(h: &Handbook, e: &Entry) -> String {
    match (&e.health, &h.health_read_at) {
        (Some(x), _) => x.summary.clone(),
        (None, None) => "Being read.".to_owned(),
        (None, Some(_)) => "Could not be read right now: see its page.".to_owned(),
    }
}

/// Its numbers in words: who used it, its tasks, its feedback.
#[must_use]
pub fn numbers(x: &HealthBrief) -> Vec<String> {
    let mut out = vec![format!("used by {} of {} active people", x.users, x.active)];
    if let Some((done, n)) = x.completion.filter(|(_, n)| *n > 0) {
        out.push(format!(
            "finished {} ({done} of {n} sessions)",
            targets::show("completion", done as f64 / n as f64)
        ));
    }
    match x.feedback {
        Some((0, _)) | None => {}
        Some((n, Some(mean))) => out.push(format!(
            "{n} feedback{}, {mean:.1} / 5",
            if n == 1 { "" } else { "s" }
        )),
        Some((n, None)) => out.push(format!("{n} feedback{}", if n == 1 { "" } else { "s" })),
    }
    out
}

/// Its targets in words: `completion 80% (met)`.
#[must_use]
pub fn targets_words(e: &Entry) -> Vec<String> {
    let checks: BTreeMap<&str, &TargetCheck> = e
        .health
        .iter()
        .flat_map(|h| h.targets.iter())
        .map(|c| (c.measure, c))
        .collect();
    e.targets
        .entries()
        .into_iter()
        .map(|(k, v)| {
            let state = checks.get(k).map_or("not read yet", |c| match c.state {
                targets::MET => "met",
                targets::MISSED => "missed",
                _ => "not checked",
            });
            format!("{k} {} ({state})", targets::show_target(k, v))
        })
        .collect()
}

/// The handbook in Markdown.
#[must_use]
pub fn markdown(h: &Handbook) -> String {
    let mut s = String::new();
    let _ = writeln!(s, "# Product handbook\n");
    let _ = writeln!(
        s,
        "{} features · map version {} · {}\n",
        h.features, h.map_version, h.environment
    );
    if let Some(w) = without_owner_words(&h.without_owner) {
        let _ = writeln!(s, "{w}\n");
    }
    for n in &h.notes {
        let _ = writeln!(s, "> {n}");
    }
    for a in &h.areas {
        let _ = writeln!(s, "\n## {}", a.name.as_deref().unwrap_or("No area"));
        for e in &a.features {
            let _ = writeln!(s, "\n### {} (`{}`)\n", one_line(&e.name, 120), e.key);
            if let Some(p) = &e.purpose {
                let _ = writeln!(s, "{p}\n");
            }
            let _ = writeln!(s, "- **Health:** {}", health_words(h, e));
            if let Some(x) = &e.health {
                let _ = writeln!(s, "- **Numbers:** {}", numbers(x).join(" · "));
            }
            let _ = writeln!(s, "- **Used by:** {}", use_words(h, e));
            if let Some(n) = &e.finding {
                let _ = writeln!(s, "- **Finding:** {}", n.line());
            }
            if let Some(w) = waiting_words(e) {
                let _ = writeln!(s, "- **To decide:** {w}");
            }
            if let Some(g) = goals_words(e) {
                let _ = writeln!(s, "- **Goals:** {g}");
            }
            if let Some(o) = &e.owner {
                let _ = writeln!(
                    s,
                    "- **Owner:** {}{}",
                    o.words(),
                    e.owner_news.map_or_else(String::new, |n| format!(", {n}"))
                );
            }
            if !e.outcomes.is_empty() {
                let names: Vec<&str> = e.outcomes.iter().map(|o| o.name.as_str()).collect();
                let _ = writeln!(s, "- **Serves:** {}", names.join("; "));
            }
            let _ = writeln!(
                s,
                "- **Stage:** {}{}",
                e.stage,
                e.cadence
                    .as_deref()
                    .map_or_else(String::new, |c| format!(" · **Expected use:** {c}"))
            );
            if !e.says.is_empty() {
                let words: Vec<String> = e.says.iter().map(|w| format!("“{w}”")).collect();
                let _ = writeln!(s, "- **Users call it:** {}", words.join(", "));
            }
            if !e.routes.is_empty() {
                let r: Vec<String> = e.routes.iter().map(|r| format!("`{r}`")).collect();
                let _ = writeln!(s, "- **Pages:** {}", r.join(", "));
            }
            if let Some(ok) = &e.success {
                let _ = writeln!(s, "- **Success:** `{ok}`");
            }
            let t = targets_words(e);
            if !t.is_empty() {
                let _ = writeln!(s, "- **Targets:** {}", t.join(" · "));
            }
            if !e.releases.is_empty() {
                let r: Vec<String> = e
                    .releases
                    .iter()
                    .map(|(r, n)| {
                        format!("{} ({n} file{})", inert(r), if *n == 1 { "" } else { "s" })
                    })
                    .collect();
                let _ = writeln!(s, "- **Releases that touched its code:** {}", r.join(", "));
            }
            if !e.tickets.is_empty() {
                let t: Vec<String> = e
                    .tickets
                    .iter()
                    .map(|t| {
                        format!(
                            "“{}” ({}{})",
                            inert(&t.title),
                            t.state,
                            t.learned
                                .as_deref()
                                .map_or_else(String::new, |l| format!(", {l}"))
                        )
                    })
                    .collect();
                let _ = writeln!(s, "- **Tickets:** {}", t.join(" · "));
            }
        }
    }
    s
}

#[cfg(test)]
mod tests;
