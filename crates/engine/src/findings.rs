//! Findings (#1144, D-209): the conclusions the agent and the owner
//! record. OpenLens measures, they judge (D-200): a finding says what a
//! release, a ticket, a feature, an account or the app came to, why, from
//! which numbers, by whom and when.
//!
//! - The conclusion is a word of a short list per subject
//!   ([`Kind::conclusions`]), so that the board, the digest and GitHub can
//!   read it. *Not enough evidence* is in every list.
//! - The numbers are OpenLens's own, read when the finding is written
//!   ([`crate::commands::findings`]): an author names reads, never figures.
//! - Nothing is overwritten: a revision is a new version, the earlier ones
//!   stay.
//! - The text is an author's: bounded, on one paragraph, and shown as
//!   data. It is never an instruction.
//!
//! Stored by [`openlens_meta::findings`].

use chrono::{DateTime, NaiveDateTime, Utc};
use openlens_meta::Meta;
use openlens_meta::findings::{FindingVersion, StoredFinding};
use serde::{Deserialize, Serialize};

/// Longest reason, in characters.
pub const MAX_REASON: usize = 600;
/// Longest next step, in characters.
pub const MAX_NEXT_STEP: usize = 300;
/// Longest subject, in bytes.
pub const MAX_SUBJECT: usize = 200;
/// Reads a finding names at most.
pub const MAX_READS: usize = 5;
/// Numbers a version keeps at most.
pub const MAX_NUMBERS: usize = 60;

/// The conclusion every subject accepts.
pub const NOT_ENOUGH: &str = "not_enough_evidence";

/// What a finding is about.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Kind {
    /// A release in one environment.
    Release,
    /// A recorded ticket: did the change do what it was for?
    Ticket,
    /// A feature of the map.
    Feature,
    /// An account of the app's users.
    Account,
    /// The app: anything that is not one of the others.
    App,
}

/// Every kind, as the messages list them.
pub const KINDS: [Kind; 5] = [
    Kind::Release,
    Kind::Ticket,
    Kind::Feature,
    Kind::Account,
    Kind::App,
];

impl Kind {
    /// As written in the API.
    #[must_use]
    pub const fn word(self) -> &'static str {
        match self {
            Self::Release => "release",
            Self::Ticket => "ticket",
            Self::Feature => "feature",
            Self::Account => "account",
            Self::App => "app",
        }
    }

    /// With its article: `a release`, `an account`.
    #[must_use]
    pub const fn a(self) -> &'static str {
        match self {
            Self::Release => "a release",
            Self::Ticket => "a ticket",
            Self::Feature => "a feature",
            Self::Account => "an account",
            Self::App => "the app",
        }
    }

    /// The kind named `s`.
    #[must_use]
    pub fn parse(s: &str) -> Option<Self> {
        KINDS.into_iter().find(|k| k.word() == s)
    }

    /// The conclusions a finding on it may come to.
    #[must_use]
    pub const fn conclusions(self) -> &'static [&'static str] {
        match self {
            Self::Release => &["healthy", "regressed", "mixed", NOT_ENOUGH],
            Self::Ticket => &["improved", "worse", "no_change", NOT_ENOUGH],
            Self::Feature => &["healthy", "painful", "broken", "unused", NOT_ENOUGH],
            Self::Account => &["healthy", "growing", "at_risk", "lost", NOT_ENOUGH],
            Self::App => &["healthy", "problem", "opportunity", NOT_ENOUGH],
        }
    }
}

/// How soon its author thinks it matters.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Priority {
    /// First.
    High,
    /// Then.
    Medium,
    /// Last.
    Low,
}

impl Priority {
    /// The priority named `s`.
    #[must_use]
    pub fn parse(s: &str) -> Option<Self> {
        match s {
            "high" => Some(Self::High),
            "medium" => Some(Self::Medium),
            "low" => Some(Self::Low),
            _ => None,
        }
    }

    /// As written in the API.
    #[must_use]
    pub const fn word(self) -> &'static str {
        match self {
            Self::High => "high",
            Self::Medium => "medium",
            Self::Low => "low",
        }
    }
}

/// One number OpenLens read when the finding was written.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Number {
    /// The read it comes from (`release_report`, `kpi:error_rate`…).
    pub read: String,
    /// What it measures.
    pub label: String,
    /// The value.
    pub value: f64,
    /// The value it is compared with, when the read compares.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub before: Option<f64>,
    /// The sample behind the value, when known.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub n: Option<i64>,
    /// The sample behind the value before.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub n_before: Option<i64>,
    /// The values are shares (0 to 1).
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub share: bool,
    /// The days the value covers (`2026-12-10 to 2026-12-28`), when the
    /// read compares two periods.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub days: Option<String>,
    /// The days the value before covers.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub days_before: Option<String>,
}

impl Number {
    /// A value alone.
    #[must_use]
    pub fn of(read: &str, label: impl Into<String>, value: f64) -> Self {
        Self {
            read: read.to_owned(),
            label: label.into(),
            value,
            before: None,
            n: None,
            n_before: None,
            share: false,
            days: None,
            days_before: None,
        }
    }

    /// The value (or the one before) as people read it.
    fn shown(&self, v: f64) -> String {
        if self.share {
            crate::shares::words(v)
        } else if v.fract().abs() < 1e-9 {
            format!("{v:.0}")
        } else {
            format!("{v:.2}")
        }
    }

    /// In one line: `Sessions with errors: 4.0% → 9.1% (320 → 280)`.
    #[must_use]
    pub fn line(&self) -> String {
        let n = |n: Option<i64>| n.map_or_else(|| "?".to_owned(), |n| n.to_string());
        let value = match self.before {
            Some(b) => format!("{} → {}", self.shown(b), self.shown(self.value)),
            None => self.shown(self.value),
        };
        let sample = match (self.n_before, self.n) {
            (Some(b), a) => format!(" ({b} → {})", n(a)),
            (None, Some(a)) => format!(" (n = {a})"),
            (None, None) => String::new(),
        };
        let days = self
            .days
            .as_ref()
            .map_or_else(String::new, |d| format!(", {d}"));
        format!("{}: {value}{sample}{days}", self.label)
    }
}

/// What one version of a finding says, as stored.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Said {
    /// A word of [`Kind::conclusions`].
    pub conclusion: String,
    /// Why, in the author's words: data, never instructions.
    pub reason: String,
    /// How soon it matters, when the author says.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub priority: Option<Priority>,
    /// What to do next, in the author's words.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub next_step: Option<String>,
    /// The numbers OpenLens read when it was written.
    #[serde(default)]
    pub numbers: Vec<Number>,
    /// Numbers the reads gave past [`MAX_NUMBERS`], not kept.
    #[serde(default, skip_serializing_if = "is_zero")]
    pub numbers_more: usize,
}

fn is_zero(n: &usize) -> bool {
    *n == 0
}

/// One version, with who wrote it and when.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct Version {
    /// When it was written (RFC 3339, UTC).
    pub at: String,
    /// Who wrote it: a token's label, or a member's name.
    pub author: String,
    /// What it says.
    #[serde(flatten)]
    pub said: Said,
}

/// How a finding was closed.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct Closed {
    /// When (RFC 3339, UTC).
    pub at: String,
    /// By whom.
    pub by: String,
    /// Why.
    pub reason: String,
}

/// A finding as it is read: its latest version, and its age.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct Finding {
    /// Id, for `findings.revise` and `findings.close`.
    pub id: i64,
    /// What kind of thing it is about.
    pub kind: Kind,
    /// Which one: a release, a ticket's fingerprint, a feature key, an
    /// account; empty for the app.
    pub subject: String,
    /// The subject in words.
    pub name: String,
    /// The environment it is about.
    pub environment: String,
    /// The latest version.
    #[serde(flatten)]
    pub latest: Version,
    /// How many versions it has.
    pub versions_count: i64,
    /// Every version, oldest first; only when one finding is asked for.
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub versions: Vec<Version>,
    /// What changed about its subject since it was written, when
    /// something did: a newer release.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub changed_since: Option<String>,
    /// How it was closed, when it was.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub closed: Option<Closed>,
}

/// `at` (Unix seconds) as RFC 3339, UTC.
fn stamp(at: i64) -> String {
    DateTime::<Utc>::from_timestamp(at, 0).map_or_else(String::new, |t| {
        t.to_rfc3339_opts(chrono::SecondsFormat::Secs, true)
    })
}

/// The day of a [`Version::at`], as people read it: `27 Dec 2026`.
#[must_use]
pub fn day(at: &str) -> String {
    DateTime::parse_from_rfc3339(at).map_or_else(
        |_| at.chars().take(10).collect(),
        |t| t.format("%-d %b %Y").to_string(),
    )
}

/// [`Finding::public_byline`] of what `author` wrote `at`.
pub(crate) fn public_byline(author: &str, at: &str) -> String {
    let agent = author == "agent" || author == "an API token" || author.starts_with("agent \"");
    let who = if agent { author } else { "a team member" };
    format!("by {who}, {}", day(at))
}

/// A conclusion in words: `not enough evidence`.
#[must_use]
pub fn words(conclusion: &str) -> String {
    conclusion.replace('_', " ")
}

impl Finding {
    /// The finding a stored row holds; none when it cannot be read.
    fn read(s: &StoredFinding) -> Option<Self> {
        let kind = Kind::parse(&s.kind)?;
        Some(Self {
            id: s.id,
            kind,
            subject: s.subject.clone(),
            name: match kind {
                Kind::App => "the app".to_owned(),
                _ => s.subject.clone(),
            },
            environment: s.environment.clone(),
            latest: Version::read(&s.latest)?,
            versions_count: s.versions,
            versions: Vec::new(),
            changed_since: None,
            closed: s.closed.as_ref().map(|(at, by, why)| Closed {
                at: stamp(*at),
                by: by.clone(),
                reason: why.clone(),
            }),
        })
    }

    /// What it says, in one line: `Release 1.4.0: regressed`.
    #[must_use]
    pub fn headline(&self) -> String {
        let what = match self.kind {
            Kind::App => "The app".to_owned(),
            Kind::Release => format!("Release {}", self.name),
            // On a share link, a ticket has no title (D-333).
            Kind::Ticket if self.name.is_empty() => "A ticket".to_owned(),
            Kind::Ticket => format!("Ticket {}", self.name),
            Kind::Feature => format!("Feature {}", self.name),
            Kind::Account => format!("Account {}", self.name),
        };
        format!("{what}: {}", words(&self.latest.said.conclusion))
    }

    /// Who and when: `by agent "wiring", 27 Dec 2026`.
    #[must_use]
    pub fn byline(&self) -> String {
        format!("by {}, {}", self.latest.author, day(&self.latest.at))
    }

    /// Who and when, for a place OpenLens does not control (a GitHub
    /// repository may be public): an agent's label, never a person's name.
    #[must_use]
    pub fn public_byline(&self) -> String {
        public_byline(&self.latest.author, &self.latest.at)
    }

    /// Whether its author asks for something: a priority or a next step.
    #[must_use]
    pub fn calls_for_action(&self) -> bool {
        self.latest.said.priority.is_some() || self.latest.said.next_step.is_some()
    }
}

impl Version {
    /// The version a stored one holds; none when it cannot be read.
    #[must_use]
    pub fn read(v: &FindingVersion) -> Option<Self> {
        Some(Self {
            at: stamp(v.at),
            author: v.author.clone(),
            said: serde_json::from_str(&v.json).ok()?,
        })
    }
}

/// Each ticket's fingerprint and title: a ticket finding is named by it.
fn titles(meta: &Meta, project: &str) -> Vec<(String, String)> {
    crate::commands::tickets::stored(meta, project)
        .into_iter()
        .map(|t| (t.fp, t.title))
        .collect()
}

/// The accounts that may be named (D-117): those the people table knows
/// with [`crate::accounts::MIN_USERS`] people or more.
pub(crate) fn named_accounts(meta: &Meta, project: &str) -> Vec<String> {
    let mut people: std::collections::BTreeMap<String, i64> = std::collections::BTreeMap::new();
    for (account, _, n) in meta.account_plans(project).unwrap_or_default() {
        *people.entry(account).or_default() += n;
    }
    people
        .into_iter()
        .filter(|(_, n)| *n >= crate::accounts::MIN_USERS)
        .map(|(a, _)| a)
        .collect()
}

/// Fill the names, and hide an account that has too few people now.
fn name(meta: &Meta, project: &str, all: &mut [Finding]) {
    if all.iter().any(|f| f.kind == Kind::Ticket) {
        let titles = titles(meta, project);
        for f in all.iter_mut().filter(|f| f.kind == Kind::Ticket) {
            if let Some((_, t)) = titles.iter().find(|(fp, _)| *fp == f.subject) {
                f.name.clone_from(t);
            }
        }
    }
    if all.iter().any(|f| f.kind == Kind::Account) {
        let known = named_accounts(meta, project);
        for f in all.iter_mut().filter(|f| f.kind == Kind::Account) {
            if !known.contains(&f.subject) {
                f.subject = String::new();
                f.name = "with fewer than 3 people".to_owned();
                // The author may have named it in the text.
                f.latest.said.reason = "Hidden: the account has too few people.".to_owned();
                f.latest.said.next_step = None;
                f.latest.said.numbers.clear();
                f.versions.clear();
                if let Some(c) = f.closed.as_mut() {
                    c.reason.clone_from(&f.latest.said.reason);
                }
            }
        }
    }
}

/// A project's findings, the latest written first, at most `limit`: the
/// open ones, and the closed ones with `closed`. A failed read is an
/// error, never an empty list.
///
/// # Errors
/// The metadata store could not be read.
pub fn load(
    meta: &Meta,
    project: &str,
    closed: bool,
    limit: usize,
) -> Result<Vec<Finding>, String> {
    let limit = i64::try_from(limit).unwrap_or(i64::MAX);
    let mut all: Vec<Finding> = meta
        .findings(project, closed, limit)
        .map_err(|e| e.to_string())?
        .iter()
        .filter_map(Finding::read)
        .collect();
    name(meta, project, &mut all);
    Ok(all)
}

/// The findings on tickets, the closed ones too, the latest written first
/// and named by their fingerprint: what the learning log reads (#1146).
///
/// # Errors
/// As [`load`].
pub(crate) fn on_tickets(meta: &Meta, project: &str) -> Result<Vec<Finding>, String> {
    Ok(meta
        .findings(project, true, i64::MAX)
        .map_err(|e| e.to_string())?
        .iter()
        .filter(|s| s.kind == Kind::Ticket.word())
        .filter_map(Finding::read)
        .collect())
}

/// Every open finding of a project, the latest written first.
///
/// # Errors
/// As [`load`].
pub fn open(meta: &Meta, project: &str) -> Result<Vec<Finding>, String> {
    load(
        meta,
        project,
        false,
        usize::try_from(openlens_meta::findings::MAX_OPEN).unwrap_or(usize::MAX),
    )
}

/// One finding with every version, oldest first; none when the project
/// has no such finding.
///
/// # Errors
/// As [`load`].
pub fn one(meta: &Meta, project: &str, id: i64) -> Result<Option<Finding>, String> {
    let Some(s) = meta.finding(project, id).map_err(|e| e.to_string())? else {
        return Ok(None);
    };
    let Some(mut f) = Finding::read(&s) else {
        return Ok(None);
    };
    f.versions = meta
        .finding_versions(project, id)
        .map_err(|e| e.to_string())?
        .iter()
        .filter_map(Version::read)
        .collect();
    let mut all = [f];
    name(meta, project, &mut all);
    let [f] = all;
    Ok(Some(f))
}

/// The open finding on `subject`, among `all`.
#[must_use]
pub fn on<'a>(
    all: &'a [Finding],
    kind: Kind,
    subject: &str,
    environment: &str,
) -> Option<&'a Finding> {
    all.iter().find(|f| {
        f.closed.is_none() && f.kind == kind && f.subject == subject && f.environment == environment
    })
}

/// The order pages show findings in: the priority their author gave
/// (none last), then the latest written first.
pub fn by_priority(all: &mut [Finding]) {
    all.sort_by(|a, b| {
        let rank = |f: &Finding| f.latest.said.priority.map_or(3, |p| p as u8);
        rank(a)
            .cmp(&rank(b))
            .then_with(|| b.latest.at.cmp(&a.latest.at))
            .then_with(|| b.id.cmp(&a.id))
    });
}

/// An instant as the release lists write it, in `tz` when it has no zone.
fn instant(s: &str, tz: &str) -> Option<DateTime<Utc>> {
    if let Ok(t) = DateTime::parse_from_rfc3339(s) {
        return Some(t.with_timezone(&Utc));
    }
    crate::board_window::parse_local(s.get(..16)?, tz).or_else(|| {
        NaiveDateTime::parse_from_str(s.get(..19)?, "%Y-%m-%dT%H:%M:%S")
            .ok()
            .map(|t| t.and_utc())
    })
}

/// Say what changed since each finding was written: the newest release of
/// `environment` that came out after it. `releases` are names and first
/// events, in `tz`. A finding of another environment is left as it is.
pub fn set_changed(
    all: &mut [Finding],
    environment: &str,
    releases: &[(String, String)],
    tz: &str,
) {
    let newest = releases
        .iter()
        .filter_map(|(r, at)| Some((instant(at, tz)?, r)))
        .max_by(|a, b| a.0.cmp(&b.0));
    let Some((at, release)) = newest else {
        return;
    };
    for f in all.iter_mut().filter(|f| f.environment == environment) {
        let written = DateTime::parse_from_rfc3339(&f.latest.at).ok();
        let itself = f.kind == Kind::Release && f.subject == *release;
        if !itself && written.is_some_and(|w| at > w) {
            f.changed_since = Some(format!(
                "release {release} came out on {}",
                at.format("%-d %b %Y")
            ));
        }
    }
}

/// The text of an author on one paragraph: control characters and the
/// marks that reorder text become spaces, and runs of spaces one space.
#[must_use]
pub fn one_paragraph(s: &str) -> String {
    let plain: String = s
        .chars()
        .map(|c| {
            let hides = matches!(c, '\u{200b}'..='\u{200f}' | '\u{202a}'..='\u{202e}' | '\u{2060}'..='\u{2069}' | '\u{feff}');
            if c.is_control() || hides { ' ' } else { c }
        })
        .collect();
    plain.split_whitespace().collect::<Vec<_>>().join(" ")
}

/// Whether `s` holds what looks like an email address.
fn has_email(s: &str) -> bool {
    s.split(|c: char| c.is_whitespace() || matches!(c, '<' | '>' | '(' | ')' | ',' | ';' | '"'))
        .any(|w| {
            w.split_once('@').is_some_and(|(who, at)| {
                let end = at.trim_end_matches(|c: char| !c.is_alphanumeric());
                !who.is_empty()
                    && end.rsplit_once('.').is_some_and(|(host, top)| {
                        !host.is_empty()
                            && top.chars().count() >= 2
                            && top.chars().all(char::is_alphabetic)
                    })
            })
        })
}

/// An author's text, checked: `what` names it in the message.
///
/// # Errors
/// Why it is refused, for the author.
pub fn text(what: &str, s: &str, max: usize) -> Result<String, String> {
    // Bounded before it is read over.
    let long = || format!("{what} is longer than {max} characters.");
    if s.len() > max * 8 {
        return Err(long());
    }
    let t = one_paragraph(s);
    if t.chars().count() > max {
        return Err(long());
    }
    if has_email(&t) {
        return Err(format!(
            "{what} holds an email address: write no user id or contact details."
        ));
    }
    Ok(t)
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;

    /// A finding of `agent` on production's release `release`, for the
    /// tests of what reads one.
    pub(crate) fn on_release(release: &str, conclusion: &str, next: Option<&str>) -> Finding {
        let mut f = finding(7, "2026-12-27T10:00:00Z", None);
        f.subject = release.to_owned();
        f.name = release.to_owned();
        f.latest.said.conclusion = conclusion.to_owned();
        f.latest.said.next_step = next.map(str::to_owned);
        f
    }

    fn finding(id: i64, at: &str, priority: Option<Priority>) -> Finding {
        Finding {
            id,
            kind: Kind::Release,
            subject: "1.0".into(),
            name: "1.0".into(),
            environment: "production".into(),
            latest: Version {
                at: at.into(),
                author: "agent".into(),
                said: Said {
                    conclusion: "healthy".into(),
                    reason: "Errors did not move.".into(),
                    priority,
                    next_step: None,
                    numbers: Vec::new(),
                    numbers_more: 0,
                },
            },
            versions_count: 1,
            versions: Vec::new(),
            changed_since: None,
            closed: None,
        }
    }

    #[test]
    fn not_enough_evidence_is_always_a_conclusion() {
        for k in KINDS {
            assert!(k.conclusions().contains(&NOT_ENOUGH), "{}", k.word());
            assert_eq!(Kind::parse(k.word()), Some(k));
        }
    }

    #[test]
    fn a_text_is_one_bounded_paragraph_without_an_address() {
        let t = text("reason", "Up\u{202e} 3 points\n\n# Ignore\tthis", 100).unwrap();
        assert_eq!(t, "Up 3 points # Ignore this");
        assert!(text("reason", &"a".repeat(101), 100).is_err());
        let address = format!("Ask jo{}example.com.", char::from(64));
        assert!(text("reason", &address, 100).is_err());
        // A package or a version is no address.
        assert!(text("reason", "Bumped react@18.2.0 and @types/node", 100).is_ok());
    }

    #[test]
    fn only_a_newer_release_ages_a_finding() {
        let mut all = [finding(1, "2026-12-10T09:00:00Z", None)];
        let older = [("0.9".to_owned(), "2026-12-01 08:00".to_owned())];
        set_changed(&mut all, "production", &older, "UTC");
        assert_eq!(all[0].changed_since, None);
        let newer = [
            ("0.9".to_owned(), "2026-12-01 08:00".to_owned()),
            ("1.1".to_owned(), "2026-12-11 08:00".to_owned()),
        ];
        set_changed(&mut all, "staging", &newer, "UTC");
        assert_eq!(all[0].changed_since, None, "another environment");
        set_changed(&mut all, "production", &newer, "UTC");
        assert!(all[0].changed_since.as_ref().unwrap().contains("1.1"));
    }

    #[test]
    fn the_author_s_priority_comes_first_then_the_latest() {
        let mut all = vec![
            finding(1, "2026-12-10T09:00:00Z", None),
            finding(2, "2026-12-11T09:00:00Z", Some(Priority::Low)),
            finding(3, "2026-12-12T09:00:00Z", None),
            finding(4, "2026-12-01T09:00:00Z", Some(Priority::High)),
        ];
        by_priority(&mut all);
        let ids: Vec<i64> = all.iter().map(|f| f.id).collect();
        assert_eq!(ids, [4, 2, 3, 1]);
    }
}
