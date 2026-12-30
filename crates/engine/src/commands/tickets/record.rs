//! `tickets.record` (D-166): the agent says which issue it filed for a
//! finding, and OpenLens keeps it to measure its effect. OpenLens opens no
//! issue.

use chrono::NaiveDate;
use openlens_meta::Meta;
use serde::{Deserialize, Serialize};

use super::learning::edit;
use super::{Draft, GitHub, MAX_TICKETS, MAX_URL, Ticket, draft, load, project};
use crate::commands::actions::{self, Tracked};
use crate::commands::learnings::predictions::{self, Prediction};
use crate::commands::{Access, Caller, Command, Error, Host, short_hash};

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

/// The `host[:port]` of an `http(s)://` address, lowercase; `None` with
/// user information or no host.
fn authority(url: &str) -> Option<String> {
    let rest = url
        .strip_prefix("https://")
        .or_else(|| url.strip_prefix("http://"))?;
    let a = rest.split(['/', '?', '#']).next().unwrap_or("");
    (!a.is_empty() && !a.contains('@')).then(|| a.to_ascii_lowercase())
}

/// The path of an address, without its query or fragment.
fn path_of(url: &str) -> &str {
    let rest = url
        .strip_prefix("https://")
        .or_else(|| url.strip_prefix("http://"))
        .unwrap_or("");
    let rest = rest.split(['?', '#']).next().unwrap_or("");
    rest.find('/').map_or("", |i| &rest[i..])
}

/// The web host of a GitHub API base: `github.com` for `api.github.com`,
/// else the base's own host (GitHub Enterprise serves both on one host).
fn web_host(api: &str) -> Option<String> {
    authority(api).map(|a| {
        if a == "api.github.com" {
            "github.com".to_owned()
        } else {
            a
        }
    })
}

/// Whether the issue `n` at `url` is on the GitHub repository `gh.repo`:
/// an `https://` address on GitHub's web host for the configured API, with
/// the path exactly `/<owner>/<name>/issues/<n>`. Only then does the
/// hourly pass read an agent's issue and comment on it.
pub(super) fn on_repo(url: &str, gh: &GitHub, n: u64) -> bool {
    n > 0
        && url.starts_with("https://")
        && authority(url).is_some_and(|a| web_host(&gh.api).is_some_and(|w| a == w))
        && path_of(url).trim_end_matches('/').to_ascii_lowercase()
            == format!("/{}/issues/{n}", gh.repo.to_ascii_lowercase())
}

/// Whether `url` is a GitHub issue address (`/<owner>/<name>/issues/<n>`
/// on `github.com` or on the configured GitHub's web host).
fn github_style(url: &str, gh: Option<&GitHub>) -> bool {
    let on_host = authority(url).is_some_and(|a| {
        a == "github.com" || gh.and_then(|g| web_host(&g.api)).is_some_and(|w| a == w)
    });
    let parts: Vec<&str> = path_of(url).trim_end_matches('/').split('/').collect();
    on_host
        && matches!(parts.as_slice(), ["", o, r, "issues", n]
            if !o.is_empty() && !r.is_empty() && !n.is_empty() && n.bytes().all(|b| b.is_ascii_digit()))
}

/// How the hourly pass follows a ticket's issue.
#[derive(Clone, Copy)]
pub(super) enum Follow<'a> {
    /// On the project's repository: read it to know when it closes, and
    /// comment the finding on it.
    GitHub(&'a GitHub),
    /// A GitHub issue that cannot be commented on now (no repository set,
    /// or another one): wait until it can be read.
    Wait,
    /// Another tracker: followed from the closing day the agent recorded,
    /// the finding kept in OpenLens only.
    Agent,
}

/// How the hourly pass follows `t` (D-166). A ticket OpenLens filed
/// before D-166 is followed by its number on the configured repository,
/// as it always was (the repository may have been renamed); an agent's
/// one only when its address is on that repository.
pub(super) fn follow<'a>(t: &Ticket, gh: Option<&'a GitHub>) -> Follow<'a> {
    let Some((n, url)) = &t.issue else {
        return Follow::Wait;
    };
    match gh {
        Some(g) if !t.recorded && *n > 0 => Follow::GitHub(g),
        _ if !t.recorded => Follow::Wait,
        Some(g) if on_repo(url, g, *n) => Follow::GitHub(g),
        _ if github_style(url, gh) => Follow::Wait,
        _ => Follow::Agent,
    }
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
pub(super) fn valid_day(d: &str) -> bool {
    NaiveDate::parse_from_str(d, "%Y-%m-%d").is_ok()
}

/// The day to keep for an issue closed on `closed`: not before the
/// ticket's day, nor after `today` (UTC) but for the one day an agent's
/// clock may be ahead of it (D-259). That day is kept as `today`: the
/// issue is closed already, and a release of today may ship it.
fn closing_day(closed: &str, created: &str, today: NaiveDate) -> Option<String> {
    let day = |d: &str| NaiveDate::parse_from_str(d, "%Y-%m-%d").ok();
    let (c, from) = (day(closed)?, day(created)?);
    (from <= c && c <= today.succ_opt()?).then(|| c.min(today).format("%Y-%m-%d").to_string())
}

/// Tickets still followed: one with a conclusion, or whose issue was closed
/// without being done, no longer counts toward [`MAX_TICKETS`].
fn followed(all: &[Ticket]) -> usize {
    all.iter()
        .filter(|t| t.outcome.is_none() && t.dropped.is_none())
        .count()
}

/// Record the issue filed for a drafted finding, or update the one still
/// followed for it (its address, number, flag and closing day). A new
/// address or closing day forgets the release found for the old one. An
/// issue closed without being done is followed again (D-278).
pub(super) fn record(
    meta: &Meta,
    project: &str,
    d: Draft,
    issue: (u64, String),
    closed: Option<String>,
    today: NaiveDate,
) -> Result<Ticket, String> {
    edit(meta, project, |all| put(all, d, issue, closed, today))
}

/// [`record`] in the tickets `all` (pure).
fn put(
    all: &mut Vec<Ticket>,
    d: Draft,
    issue: (u64, String),
    closed: Option<String>,
    today: NaiveDate,
) -> Result<Ticket, String> {
    // Still the same ticket when nothing was concluded, or when it is the
    // same issue (a closing day recorded after the finding).
    let open = all.iter_mut().find(|t| {
        t.fp == d.ticket.fp
            && match &t.concluded {
                None => t.outcome.is_none(),
                Some(c) => !c.kept && t.issue.as_ref() == Some(&issue),
            }
    });
    let created = open
        .as_ref()
        .map_or(d.ticket.created.clone(), |t| t.created.clone());
    let closed = match closed {
        Some(c) => Some(closing_day(&c, &created, today).ok_or_else(|| {
            format!(
                "closed is the day the issue was closed: not before the ticket's day ({created}), nor after today where you are."
            )
        })?),
        None => None,
    };
    let t = match open {
        Some(t) => {
            if t.issue.as_ref() != Some(&issue) {
                // Another issue: what was found for the old one is gone.
                t.shipped_in = None;
                t.closed = None;
                t.closed_at = None;
                t.dropped = None;
            }
            if t.dropped.take().is_some() {
                t.closed = None;
                t.closed_at = None;
            }
            if let Some(c) = closed
                && t.closed.as_ref() != Some(&c)
            {
                t.shipped_in = None;
                t.closed = Some(c);
                t.closed_at = None;
            }
            t.issue = Some(issue);
            if d.ticket.flag.is_some() {
                t.flag = d.ticket.flag;
            }
            t.recorded = true;
            t.clone()
        }
        None => {
            if followed(all) >= MAX_TICKETS {
                return Err(format!(
                    "This project already follows {MAX_TICKETS} tickets; no more can be recorded until a finding concludes on some."
                ));
            }
            let mut t = d.ticket;
            // The finding came back: what was said of the ticket before
            // stays with it, and is not said of this one.
            for old in all.iter_mut().filter(|o| o.fp == t.fp) {
                if let Some(c) = old.concluded.as_mut() {
                    c.kept = true;
                    t.seen_finding = t.seen_finding.max(c.finding);
                }
            }
            t.issue = Some(issue);
            t.closed = closed;
            t.closed_at = None;
            t.dropped = None;
            t.shipped_in = None;
            t.outcome = None;
            t.concluded = None;
            t.commented = None;
            t.recorded = true;
            all.push(t.clone());
            t
        }
    };
    Ok(t)
}

/// The draft to record when the finding has left the findings: the ticket
/// already recorded for it and still followed, else the one an agent's
/// proposal drafted (pure).
pub(super) fn fallback(fp: &str, tickets: &[Ticket], proposals: &[Tracked]) -> Option<Draft> {
    tickets
        .iter()
        .find(|t| t.fp == fp && t.outcome.is_none())
        .map(|t| Draft {
            ticket: t.clone(),
            markdown: String::new(),
            app_outcomes: Vec::new(),
        })
        .or_else(|| {
            proposals
                .iter()
                .find(|a| a.id == fp)
                .and_then(|a| a.proposed.as_ref())
                .map(|p| p.draft.clone())
        })
}

/// The stored draft `d`, behind `flag` when the agent names one.
pub(super) fn flagged(mut d: Draft, flag: Option<&str>) -> Result<Draft, Error> {
    if let Some(f) = flag {
        if !crate::insights::valid_flag(f) {
            return Err(Error::Invalid(
                "A flag key is lowercase letters, digits, - and _.".into(),
            ));
        }
        d.ticket.flag = Some(f.to_owned());
    }
    Ok(d)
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
    /// The day the issue was closed (`YYYY-MM-DD`, not before the ticket's
    /// day nor after today where the agent is, D-259), for an issue
    /// OpenLens does not read (not on the project's GitHub repository).
    #[serde(default)]
    pub closed: Option<String>,
    /// What the agent expects of the change (#1092, D-235), before it is
    /// closed.
    #[serde(default)]
    pub prediction: Option<Prediction>,
    /// The app's public address, for the links of the draft kept with it.
    #[serde(default)]
    pub host: String,
}

/// `tickets.record`: the agent says which issue it filed for a finding
/// (D-166). The ticket is drafted from the finding as it is now (metric,
/// baseline, target) and kept with the issue's address, so the hourly pass
/// follows it to the release that ships it and `tickets.measure` reads its
/// effect from there. Recording
/// the same finding again updates the ticket still followed. A finding
/// that left the findings is recorded from the ticket already recorded or
/// its proposal's draft. A finding with neither, a malformed address or
/// day, or [`MAX_TICKETS`] tickets still followed is [`Error::Invalid`].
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
        let flag = input
            .flag
            .as_deref()
            .map(str::trim)
            .filter(|f| !f.is_empty());
        let (kind, subject) = (input.kind.as_str(), input.subject.as_str());
        let tracked = actions::read(host.meta(), &p.id)?;
        let d = match actions::removal::approved(&tracked, &p.id, kind, subject) {
            // What the person approved: the finding alone says to fix the
            // feature, not to remove it (D-385).
            Some(d) => flagged(d, flag)?,
            None => match draft(host, &p, kind, subject, &input.host, flag).await {
                Ok(d) => d,
                // The finding has left the findings: the ticket recorded for
                // it, or the draft of its proposal (as approving did, D-114).
                Err(e) => {
                    let fp = short_hash(&format!("{}|{kind}|{subject}", p.id));
                    let d = fallback(&fp, &load(host.meta(), &p.id), &tracked)
                        .ok_or(Error::Invalid(e))?;
                    flagged(d, flag)?
                }
            },
        };
        if input.prediction.is_some() && closed.is_some() {
            return Err(Error::Invalid(
                "prediction: this change is already closed. Predict before it ships.".into(),
            ));
        }
        let expected = predictions::ready(
            host.meta(),
            &p.id,
            &d.ticket.fp,
            predictions::Author::Agent,
            input.prediction.as_ref(),
        )?;
        let today = chrono::Utc::now().date_naive();
        let t = record(
            host.meta(),
            &p.id,
            d,
            (number, url.to_owned()),
            closed,
            today,
        )
        .map_err(Error::Invalid)?;
        predictions::keep(host.meta(), &p.id, expected.as_ref())?;
        Ok(t)
    }
}
