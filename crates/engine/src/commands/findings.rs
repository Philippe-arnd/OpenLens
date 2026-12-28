//! Findings as commands (#1144, D-209): the agent and the owner record
//! what the numbers mean, revise it and close it. The rules are in
//! [`crate::findings`]; the numbers a finding keeps are read here, when
//! it is written (`findings/reads.rs`).
//!
//! - `findings.record`: a conclusion on a release, a ticket, a feature, an
//!   account or the app. A release, a ticket, a feature and an account
//!   have one open finding: a second conclusion on it is a revision.
//! - `findings.revise`: a new version. The earlier ones stay.
//! - `findings.close`: it does not hold any more, or it was acted on.
//! - `findings.list`: the open ones by priority, or one with every
//!   version.
//!
//! Recording needs write access: a read token never does it. The author is
//! the caller, as the adapter names them, never a name the input gives.

use openlens_meta::Project;
use openlens_meta::findings::{
    FindingSubject, FindingVersion, MAX_OPEN, MAX_VERSIONS, Recorded, Revised,
};
use serde::{Deserialize, Serialize};

use super::{Access, Caller, Command, Error, Host, tickets};
use crate::accounts::{self, AccountHealth};
use crate::findings::{
    self as rules, Finding, KINDS, Kind, MAX_NEXT_STEP, MAX_REASON, MAX_SUBJECT, Priority, Said,
};
use crate::releases::PRODUCTION;

mod reads;
pub use self::reads::READS;
use self::reads::Read;

/// Findings a list gives by default.
pub const LIMIT: usize = 50;
/// Findings a list gives at most.
pub const MAX_LIMIT: usize = 200;
/// Longest author kept, in characters.
const MAX_AUTHOR: usize = 120;

/// What a finding is about, checked.
#[derive(Debug, Clone)]
pub(super) struct Subject {
    kind: Kind,
    subject: String,
    environment: String,
}

fn storage(e: impl std::fmt::Display) -> Error {
    Error::Storage(e.to_string())
}

fn unavailable(e: impl std::fmt::Display) -> Error {
    Error::Unavailable(e.to_string())
}

fn given(s: Option<&str>) -> Option<&str> {
    s.map(str::trim).filter(|s| !s.is_empty())
}

async fn project<H: Host>(host: &H, id: &str) -> Result<Project, Error> {
    host.project(id).await.ok_or(Error::NotFound)
}

/// The numbers of the account `name`, when it may be named: with fewer
/// than [`accounts::MIN_USERS`] people it answers as an unknown one.
pub(super) async fn account<H: Host>(
    host: &H,
    p: &Project,
    name: &str,
    environment: &str,
) -> Result<AccountHealth, Error> {
    let unknown = || {
        Error::Invalid(format!(
            "No account of this name with {} people or more: `accounts` lists them.",
            accounts::MIN_USERS
        ))
    };
    if !rules::named_accounts(host.meta(), &p.id)
        .iter()
        .any(|a| a == name)
    {
        return Err(unknown());
    }
    let f = crate::Filters {
        environment: environment.to_owned(),
        ..crate::Filters::default()
    };
    let known: Vec<_> = host
        .meta()
        .account_plans(&p.id)
        .map_err(unavailable)?
        .into_iter()
        .filter(|(a, _, _)| a == name)
        .collect();
    let now = chrono::Utc::now();
    let (activity, _) = accounts::activity(host.query(), &p.id, &f, now, Some(name))
        .await
        .map_err(unavailable)?;
    accounts::assemble(&known, &activity, now.date_naive())
        .0
        .into_iter()
        .find(|a| a.account == name)
        .ok_or_else(unknown)
}

/// The subject named by the input, or why there is none.
async fn subject<H: Host>(
    host: &H,
    caller: &Caller,
    p: &Project,
    kind: &str,
    name: Option<&str>,
    environment: Option<&str>,
) -> Result<Subject, Error> {
    let kind = Kind::parse(kind.trim()).ok_or_else(|| {
        let all: Vec<&str> = KINDS.iter().map(|k| k.word()).collect();
        Error::Invalid(format!("kind is one of: {}.", all.join(", ")))
    })?;
    let environment = given(environment).unwrap_or(PRODUCTION).to_owned();
    let name = given(name).unwrap_or_default();
    if name.len() > MAX_SUBJECT || environment.len() > MAX_SUBJECT {
        return Err(Error::Invalid(format!(
            "subject and environment are {MAX_SUBJECT} bytes at most."
        )));
    }
    // A ticket and a feature are not of one environment: their findings
    // read production.
    let environment = match kind {
        Kind::Release => environment,
        _ if environment == PRODUCTION => environment,
        _ => {
            return Err(Error::Invalid(format!(
                "A finding about {} is on production: name no other environment.",
                kind.a()
            )));
        }
    };
    let subject = match kind {
        Kind::App if name.is_empty() || name == "app" => String::new(),
        Kind::App => {
            return Err(Error::Invalid(
                "A finding about the app names no subject.".into(),
            ));
        }
        _ if name.is_empty() => {
            return Err(Error::Invalid(format!(
                "subject is needed: which {}?",
                kind.word()
            )));
        }
        Kind::Release => {
            if !super::releases::names(host, caller, &p.id, &environment)
                .await?
                .iter()
                .any(|(r, _)| r == name)
            {
                return Err(Error::Invalid(format!(
                    "No such release in {environment} over the last {} days: `releases` lists them.",
                    crate::releases::WINDOW_DAYS
                )));
            }
            name.to_owned()
        }
        Kind::Ticket => {
            if !tickets::stored(host.meta(), &p.id)
                .iter()
                .any(|t| t.fp == name)
            {
                return Err(Error::Invalid(
                    "No such ticket: subject is the `fp` that `tickets` gives.".into(),
                ));
            }
            name.to_owned()
        }
        Kind::Feature => {
            let map = host.feature_map(&p.id).await;
            map.as_ref()
                .and_then(|(m, _)| m.current_key(name))
                .map(str::to_owned)
                .ok_or_else(|| {
                    Error::Invalid(
                        "No such feature in the feature map: `map_overview` lists them.".into(),
                    )
                })?
        }
        Kind::Account => account(host, p, name, &environment).await?.account,
    };
    Ok(Subject {
        kind,
        subject,
        environment,
    })
}

/// What an author writes, for a new finding and a revision.
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct Words {
    /// A conclusion of the subject's list ([`Kind::conclusions`]).
    pub conclusion: String,
    /// Why, in one paragraph: no user id, no contact details.
    pub reason: String,
    /// `high`, `medium` or `low`.
    #[serde(default)]
    pub priority: Option<String>,
    /// What to do next.
    #[serde(default)]
    pub next_step: Option<String>,
    /// The reads whose numbers it rests on ([`READS`]); without any, the
    /// one about the subject.
    #[serde(default)]
    pub reads: Vec<String>,
}

/// The author's words checked, before any number is read.
fn check(kind: Kind, w: &Words) -> Result<(Said, Vec<Read>), Error> {
    let conclusion = w.conclusion.trim();
    if !kind.conclusions().contains(&conclusion) {
        return Err(Error::Invalid(format!(
            "conclusion for {} is one of: {}.",
            kind.a(),
            kind.conclusions().join(", ")
        )));
    }
    let reason = rules::text("reason", &w.reason, MAX_REASON).map_err(Error::Invalid)?;
    if reason.is_empty() {
        return Err(Error::Invalid(
            "reason is needed: say why, from the numbers.".into(),
        ));
    }
    let next_step = match given(w.next_step.as_deref()) {
        Some(s) => Some(rules::text("next_step", s, MAX_NEXT_STEP).map_err(Error::Invalid)?)
            .filter(|s| !s.is_empty()),
        None => None,
    };
    let priority = match given(w.priority.as_deref()) {
        Some(s) => Some(
            Priority::parse(s)
                .ok_or_else(|| Error::Invalid("priority is high, medium or low.".into()))?,
        ),
        None => None,
    };
    let reads = reads::parse(&w.reads, kind)?;
    Ok((
        Said {
            conclusion: conclusion.to_owned(),
            reason,
            priority,
            next_step,
            numbers: Vec::new(),
            numbers_more: 0,
        },
        reads,
    ))
}

/// The version to store: the words with the numbers read now.
async fn version<H: Host>(
    host: &H,
    caller: &Caller,
    p: &Project,
    about: &Subject,
    (mut said, reads): (Said, Vec<Read>),
    by: &str,
) -> Result<FindingVersion, Error> {
    let (numbers, more) = Box::pin(reads::numbers(host, caller, p, about, &reads)).await?;
    said.numbers = numbers;
    said.numbers_more = more;
    let author: String = rules::one_paragraph(by).chars().take(MAX_AUTHOR).collect();
    Ok(FindingVersion {
        at: chrono::Utc::now().timestamp(),
        author: if author.is_empty() {
            "unknown".to_owned()
        } else {
            author
        },
        json: serde_json::to_string(&said).map_err(storage)?,
    })
}

/// The finding `id` with every version, as stored now.
fn read_back<H: Host>(host: &H, project: &str, id: i64) -> Result<Finding, Error> {
    rules::one(host.meta(), project, id)
        .map_err(unavailable)?
        .ok_or_else(no_such)
}

fn no_such() -> Error {
    Error::Invalid("No such finding: `findings` lists them with their id.".into())
}

/// The input of `findings.record`.
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct RecordInput {
    /// Project id.
    pub project: String,
    /// `release`, `ticket`, `feature`, `account` or `app`.
    pub kind: String,
    /// Which one: a release's name, a ticket's `fp`, a feature key, an
    /// account; nothing for the app.
    #[serde(default)]
    pub subject: Option<String>,
    /// A release's environment (production when absent).
    #[serde(default)]
    pub environment: Option<String>,
    /// What the author writes.
    #[serde(flatten)]
    pub words: Words,
    /// Who records it, as the adapter names the caller.
    #[serde(default)]
    pub by: String,
}

/// `findings.record`: a new finding, with the numbers OpenLens reads now.
/// An unknown subject, conclusion or read is [`Error::Invalid`] with the
/// valid ones; numbers that cannot be read keep nothing.
pub struct Record;

impl Command for Record {
    const NAME: &'static str = "findings.record";
    const ACCESS: Access = Access::Write;
    type Input = RecordInput;
    type Output = Finding;

    async fn run<H: Host>(host: &H, caller: &Caller, input: RecordInput) -> Result<Finding, Error> {
        let p = project(host, &input.project).await?;
        let about = subject(
            host,
            caller,
            &p,
            &input.kind,
            input.subject.as_deref(),
            input.environment.as_deref(),
        )
        .await?;
        let words = check(about.kind, &input.words)?;
        let v = version(host, caller, &p, &about, words, &input.by).await?;
        let stored = host
            .meta()
            .record_finding(
                &p.id,
                FindingSubject {
                    kind: about.kind.word(),
                    subject: &about.subject,
                    environment: &about.environment,
                    alone: about.kind != Kind::App,
                },
                &v,
            )
            .map_err(storage)?;
        match stored {
            Recorded::New(id) => read_back(host, &p.id, id),
            Recorded::AlreadyOpen(id) => Err(Error::Invalid(format!(
                "Finding {id} is already open on this {}: revise it instead, its earlier \
                 versions stay.",
                about.kind.word()
            ))),
            Recorded::Full => Err(Error::Invalid(format!(
                "This project has {MAX_OPEN} open findings: close those that no longer hold."
            ))),
        }
    }
}

/// The input of `findings.revise`.
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct ReviseInput {
    /// Project id.
    pub project: String,
    /// The finding's id.
    pub id: i64,
    /// What the author writes now; what is left out is not carried over.
    #[serde(flatten)]
    pub words: Words,
    /// Who revises it, as the adapter names the caller.
    #[serde(default)]
    pub by: String,
}

/// `findings.revise`: a new version of an open finding, with its numbers
/// read again. The earlier versions stay.
pub struct Revise;

impl Command for Revise {
    const NAME: &'static str = "findings.revise";
    const ACCESS: Access = Access::Write;
    type Input = ReviseInput;
    type Output = Finding;

    async fn run<H: Host>(host: &H, caller: &Caller, input: ReviseInput) -> Result<Finding, Error> {
        let p = project(host, &input.project).await?;
        let s = host
            .meta()
            .finding(&p.id, input.id)
            .map_err(unavailable)?
            .ok_or_else(no_such)?;
        let closed = || Error::Invalid("This finding is closed: record a new one.".into());
        if s.closed.is_some() {
            return Err(closed());
        }
        let kind = Kind::parse(&s.kind).ok_or_else(no_such)?;
        let about = Subject {
            kind,
            subject: s.subject,
            environment: s.environment,
        };
        // An account that has too few people now is hidden: no new text on it.
        if kind == Kind::Account {
            account(host, &p, &about.subject, &about.environment).await?;
        }
        let words = check(kind, &input.words)?;
        let v = version(host, caller, &p, &about, words, &input.by).await?;
        match host
            .meta()
            .revise_finding(&p.id, input.id, &v)
            .map_err(storage)?
        {
            Revised::Done => read_back(host, &p.id, input.id),
            Revised::Unknown => Err(no_such()),
            Revised::Closed => Err(closed()),
            Revised::Full => Err(Error::Invalid(format!(
                "This finding has {MAX_VERSIONS} versions: close it and record a new one."
            ))),
        }
    }
}

/// The input of `findings.close`.
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct CloseInput {
    /// Project id.
    pub project: String,
    /// The finding's id.
    pub id: i64,
    /// Why it is closed (required).
    pub reason: String,
    /// Who closes it, as the adapter names the caller.
    #[serde(default)]
    pub by: String,
}

/// `findings.close`: the finding leaves the board and the digest; it stays
/// readable with its versions, who closed it and why.
pub struct Close;

impl Command for Close {
    const NAME: &'static str = "findings.close";
    const ACCESS: Access = Access::Write;
    type Input = CloseInput;
    type Output = Finding;

    async fn run<H: Host>(host: &H, _: &Caller, input: CloseInput) -> Result<Finding, Error> {
        let p = project(host, &input.project).await?;
        let why = rules::text("reason", &input.reason, MAX_REASON).map_err(Error::Invalid)?;
        if why.is_empty() {
            return Err(Error::Invalid("Say why it is closed.".into()));
        }
        let by: String = rules::one_paragraph(&input.by)
            .chars()
            .take(MAX_AUTHOR)
            .collect();
        let now = chrono::Utc::now().timestamp();
        if !host
            .meta()
            .close_finding(&p.id, input.id, now, &by, &why)
            .map_err(storage)?
        {
            return Err(Error::Invalid("No open finding has this id.".into()));
        }
        read_back(host, &p.id, input.id)
    }
}

/// The input of `findings.list`.
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct ListInput {
    /// Project id.
    pub project: String,
    /// One finding, with every version.
    #[serde(default)]
    pub id: Option<i64>,
    /// Only the findings about this kind of thing.
    #[serde(default)]
    pub kind: Option<String>,
    /// Only the findings about this subject.
    #[serde(default)]
    pub subject: Option<String>,
    /// The closed ones too.
    #[serde(default)]
    pub closed: bool,
    /// Findings listed, 1 to 200 (50 when absent).
    #[serde(default)]
    pub limit: Option<usize>,
}

/// What `findings.list` gives.
#[derive(Debug, Clone, Serialize)]
pub struct Findings {
    /// The findings: the priority their author gave, then the latest.
    pub findings: Vec<Finding>,
    /// Findings left out by the limit.
    pub more: usize,
    /// When a finding was last written, and by whom; none when the app was
    /// never analysed.
    pub last_analysis: Option<LastAnalysis>,
}

/// The last time someone wrote a finding.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct LastAnalysis {
    /// When (RFC 3339, UTC).
    pub at: String,
    /// Who.
    pub author: String,
}

impl LastAnalysis {
    /// Of a project, its closed findings included.
    ///
    /// # Errors
    /// The findings could not be read.
    pub fn of(meta: &openlens_meta::Meta, project: &str) -> Result<Option<Self>, String> {
        // The latest written comes first.
        Ok(rules::load(meta, project, true, 1)?.pop().map(|f| Self {
            at: f.latest.at,
            author: f.latest.author,
        }))
    }

    /// In a sentence: `Last analysis: 27 Dec 2026, by agent "wiring"`.
    #[must_use]
    pub fn sentence(last: Option<&Self>) -> String {
        last.map_or_else(
            || "Not analysed yet".to_owned(),
            |l| format!("Last analysis: {}, by {}", rules::day(&l.at), l.author),
        )
    }
}

/// `findings.list`: a project's findings, each with its age.
pub struct List;

impl Command for List {
    const NAME: &'static str = "findings.list";
    const ACCESS: Access = Access::Read;
    type Input = ListInput;
    type Output = Findings;

    async fn run<H: Host>(host: &H, caller: &Caller, input: ListInput) -> Result<Findings, Error> {
        let limit = input.limit.unwrap_or(LIMIT);
        if !(1..=MAX_LIMIT).contains(&limit) {
            return Err(Error::Invalid(format!(
                "limit must be between 1 and {MAX_LIMIT}"
            )));
        }
        let kind = match given(input.kind.as_deref()) {
            Some(k) => Some(Kind::parse(k).ok_or_else(|| {
                Error::Invalid("kind is release, ticket, feature, account or app.".into())
            })?),
            None => None,
        };
        let p = project(host, &input.project).await?;
        let mut all = match input.id {
            Some(id) => vec![read_back(host, &p.id, id)?],
            None if input.closed => {
                let kept = MAX_OPEN + openlens_meta::findings::KEEP_CLOSED;
                rules::load(
                    host.meta(),
                    &p.id,
                    true,
                    usize::try_from(kept).unwrap_or(usize::MAX),
                )
                .map_err(unavailable)?
            }
            None => rules::open(host.meta(), &p.id).map_err(unavailable)?,
        };
        if let Some(k) = kind {
            all.retain(|f| f.kind == k);
        }
        if let Some(s) = given(input.subject.as_deref()) {
            all.retain(|f| f.subject == s);
        }
        rules::by_priority(&mut all);
        let more = all.len().saturating_sub(limit);
        all.truncate(limit);
        // What changed since, per environment the findings are about.
        let mut environments: Vec<String> = all.iter().map(|f| f.environment.clone()).collect();
        environments.sort();
        environments.dedup();
        let tz = caller.tz.clone().unwrap_or_else(|| "UTC".to_owned());
        for env in environments {
            let releases = super::releases::names(host, caller, &p.id, &env).await?;
            rules::set_changed(&mut all, &env, &releases, &tz);
        }
        Ok(Findings {
            findings: all,
            more,
            last_analysis: LastAnalysis::of(host.meta(), &p.id).map_err(unavailable)?,
        })
    }
}

#[cfg(test)]
mod tests;
