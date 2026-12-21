//! `tickets.record` (D-166): the agent says which issue it filed for a
//! finding, and OpenLens keeps it to measure its effect. OpenLens opens no
//! issue.

use chrono::NaiveDate;
use openlens_meta::Meta;
use serde::{Deserialize, Serialize};

use super::{Draft, MAX_TICKETS, MAX_URL, Ticket, draft, load, project, save};
use crate::commands::{Access, Caller, Command, Error, Host};

/// The issue's number, from its address: the last path segment when it is
/// all digits (`…/issues/12`, `…/-/issues/12`, `…/browse/APP-12` has none).
pub(super) fn number_of(url: &str) -> u64 {
    let path = url.split(['?', '#']).next().unwrap_or("");
    path.trim_end_matches('/')
        .rsplit('/')
        .next()
        .filter(|n| !n.is_empty() && n.len() <= 12 && n.bytes().all(|b| b.is_ascii_digit()))
        .and_then(|n| n.parse().ok())
        .unwrap_or(0)
}

/// Whether the issue `n` at `url` is on the GitHub repository `repo`
/// (`owner/name`): only then does the hourly pass read it and comment.
pub(super) fn on_repo(url: &str, repo: &str, n: u64) -> bool {
    let path = url.split(['?', '#']).next().unwrap_or("");
    n > 0
        && path
            .trim_end_matches('/')
            .to_ascii_lowercase()
            .ends_with(&format!("/{}/issues/{n}", repo.to_ascii_lowercase()))
}

/// An issue address fit to keep: `https://`, bounded, no space or control
/// character.
pub(super) fn valid_url(url: &str) -> bool {
    url.starts_with("https://")
        && url.len() > "https://".len()
        && url.len() <= MAX_URL
        && !url.chars().any(|c| c.is_whitespace() || c.is_control())
}

/// A day as `YYYY-MM-DD`.
fn valid_day(d: &str) -> bool {
    NaiveDate::parse_from_str(d, "%Y-%m-%d").is_ok()
}

/// Record the issue filed for a drafted finding, or update the one still
/// followed for it (its address, number, flag and closing day).
fn record(
    meta: &Meta,
    project: &str,
    d: Draft,
    issue: (u64, String),
    closed: Option<String>,
) -> Result<Ticket, String> {
    let mut all = load(meta, project);
    let open = all
        .iter_mut()
        .find(|t| t.fp == d.ticket.fp && t.outcome.is_none());
    let t = match open {
        Some(t) => {
            t.issue = Some(issue);
            if d.ticket.flag.is_some() {
                t.flag = d.ticket.flag;
            }
            if closed.is_some() {
                t.closed = closed;
            }
            t.clone()
        }
        None => {
            if all.len() >= MAX_TICKETS {
                return Err(format!(
                    "This project already keeps {MAX_TICKETS} tickets; no more can be recorded."
                ));
            }
            let mut t = d.ticket;
            t.issue = Some(issue);
            t.closed = closed;
            all.push(t.clone());
            t
        }
    };
    save(meta, project, &all);
    Ok(t)
}

/// The input of `tickets.record`: a finding and the issue filed for it.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct RecordInput {
    /// Project id.
    pub project: String,
    /// The finding's kind, as `tickets.draft` takes it.
    pub kind: String,
    /// The finding within its kind, as `tickets.draft` takes it.
    pub subject: String,
    /// The issue's address (`https://…`), as the agent's tracker gives it.
    pub url: String,
    /// The issue's number; read from the address's last segment when left
    /// out (`…/issues/12`).
    #[serde(default)]
    pub number: Option<u64>,
    /// The flag the change ships behind (#704).
    #[serde(default)]
    pub flag: Option<String>,
    /// The day the issue was closed (`YYYY-MM-DD`), for an issue OpenLens
    /// does not read (not on the project's GitHub repository).
    #[serde(default)]
    pub closed: Option<String>,
    /// The app's public address, for the links of the draft kept with it.
    #[serde(default)]
    pub host: String,
}

/// `tickets.record`: the agent says which issue it filed for a finding
/// (D-166). The ticket is drafted from the finding as it is now (metric,
/// baseline, target) and kept with the issue's address, so the hourly pass
/// measures it once the issue is closed and a release ships it. Recording
/// the same finding again updates the ticket still followed. A finding
/// not there any more, a malformed address or day, or a full store is
/// [`Error::Invalid`].
pub struct Record;

impl Command for Record {
    const NAME: &'static str = "tickets.record";
    const ACCESS: Access = Access::Write;
    type Input = RecordInput;
    type Output = Ticket;

    async fn run<H: Host>(host: &H, _: &Caller, input: RecordInput) -> Result<Ticket, Error> {
        let url = input.url.trim();
        if !valid_url(url) {
            return Err(Error::Invalid(format!(
                "url is the issue's https:// address, {MAX_URL} characters at most."
            )));
        }
        let closed = match input.closed.as_deref().map(str::trim) {
            Some(d) if !d.is_empty() => {
                if !valid_day(d) {
                    return Err(Error::Invalid("closed is a day: YYYY-MM-DD.".into()));
                }
                Some(d.to_owned())
            }
            _ => None,
        };
        let number = input.number.unwrap_or_else(|| number_of(url));
        let p = project(host, &input.project).await?;
        let d = draft(
            host,
            &p,
            &input.kind,
            &input.subject,
            &input.host,
            input.flag.as_deref(),
        )
        .await
        .map_err(Error::Invalid)?;
        record(host.meta(), &p.id, d, (number, url.to_owned()), closed).map_err(Error::Invalid)
    }
}
