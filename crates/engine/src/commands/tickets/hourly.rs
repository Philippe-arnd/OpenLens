//! The hourly pass over the tickets (#1146, D-211): a schedule, not a
//! command (the server's job calls it). It follows each issue to its close
//! and to the release that shipped it, and comments the finding written on
//! the ticket. It measures nothing and concludes nothing.
//!
//! An issue is read again until a release ships it (D-278): one opened
//! again waits, and one closed without being done is not followed further.

use chrono::{DateTime, Duration, Utc};
use openlens_meta::{Meta, Project};
use serde_json::{Value, json};

use super::learning::edit;
use super::record::{Follow, follow};
use super::{GitHub, Ticket, load};
use crate::commands::Host;
use crate::findings::{MAX_REASON, public_byline, words};
use crate::release_write::escape;
use crate::releases::WINDOW_DAYS;

/// Whether the ticket still waits for its issue to close or for a release.
/// One OpenLens judged before 0.19 is over, and so is one whose issue was
/// closed without being done.
fn waits(t: &Ticket) -> bool {
    t.shipped_in.is_none() && t.dropped.is_none() && t.concluded.as_ref().is_none_or(|c| !c.kept)
}

/// What GitHub says of an issue.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(super) enum Issue {
    /// It could not be read: nothing is known this hour.
    Unread,
    /// Open, or opened again.
    Open,
    /// Closed, at that time.
    Closed {
        at: DateTime<Utc>,
        /// GitHub's reason when it was not done (`not_planned`,
        /// `duplicate`).
        dropped: Option<String>,
    },
}

impl Issue {
    /// From GitHub's answer (pure). An issue closed with no reason, as
    /// before GitHub had them, was done.
    pub(super) fn of(v: &Value) -> Self {
        let closed = match v["state"].as_str() {
            Some("open") => return Self::Open,
            Some("closed") => v["closed_at"].as_str(),
            _ => None,
        };
        let Some(at) = closed.and_then(time) else {
            return Self::Unread;
        };
        Self::Closed {
            at,
            dropped: v["state_reason"]
                .as_str()
                .filter(|r| !matches!(*r, "" | "completed"))
                .map(|r| r.chars().take(40).collect()),
        }
    }

    /// Write it on the ticket. Whether a release may be looked for now: not
    /// for an issue closed when it was last read and unread this hour, which
    /// may be open again. One with only a day (an agent's, or 0.19.0's) goes
    /// on with it.
    pub(super) fn write_on(self, t: &mut Ticket) -> bool {
        match self {
            Self::Unread => t.closed_at.is_none(),
            Self::Open => {
                t.closed = None;
                t.closed_at = None;
                false
            }
            Self::Closed { at, dropped } => {
                t.closed = Some(at.format("%Y-%m-%d").to_string());
                t.closed_at = Some(at.to_rfc3339());
                t.dropped = dropped;
                t.dropped.is_none()
            }
        }
    }
}

/// An RFC 3339 time, in UTC.
fn time(t: &str) -> Option<DateTime<Utc>> {
    let t = DateTime::parse_from_rfc3339(t).ok()?;
    Some(t.with_timezone(&Utc))
}

/// A time as the releases' first events are written, in UTC.
fn minute(t: DateTime<Utc>) -> String {
    t.format("%Y-%m-%d %H:%M").to_string()
}

/// The first of `releases` (the minute each was first seen, and its name)
/// seen once the issue of `t` was closed, as `release|day` (pure). By the
/// minute it was closed; by the day when no more is known.
pub(super) fn shipped(t: &Ticket, releases: &[(String, String)]) -> Option<String> {
    let day = t.closed.as_deref()?;
    let at = t.closed_at.as_deref().and_then(time).map(minute);
    // `YYYY-MM-DD HH:MM` sorts by time, and after its day alone.
    let from = at.as_deref().unwrap_or(day);
    let (seen, release) = releases.iter().filter(|(s, _)| s.as_str() >= from).min()?;
    Some(format!("{release}|{}", seen.get(..10).unwrap_or("")))
}

/// Production's releases over 90 days, with the minute each was first seen.
/// One already there on the first of these days may be older, so nothing
/// says that it came after an issue: it is left out.
async fn seen<H: Host>(host: &H, project: &str) -> Vec<(String, String)> {
    let from = minute(Utc::now() - Duration::days(WINDOW_DAYS - 1));
    let all = crate::board_filters::releases_seen(host.query(), project).await;
    all.unwrap_or_default()
        .into_iter()
        .map(|r| (r.first_seen, r.release))
        .filter(|(seen, _)| *seen > from)
        .collect()
}

/// The version of the finding on `t` that its issue has not been told.
fn to_say(t: &Ticket) -> Option<(i64, i64)> {
    let c = t.concluded.as_ref().filter(|c| !c.kept)?;
    c.finding.filter(|v| t.commented != Some(*v))
}

/// The comment: the finding's conclusion, author, days and reason, every
/// outside text escaped, and no person named: the repository may be public
/// (pure).
pub(super) fn comment(t: &Ticket) -> Option<String> {
    let ((word, why), c) = (t.outcome.as_ref()?, t.concluded.as_ref()?);
    let by = public_byline(&c.by, c.at.as_deref()?);
    let shipped = t.shipped_in.as_deref().map_or_else(String::new, |s| {
        let release = s.split('|').next().unwrap_or("");
        format!(" Shipped in {}.", escape(release, 100))
    });
    let days = c.days.as_ref().map_or_else(String::new, |d| {
        format!(" Measured over {}.", escape(d, 60))
    });
    Some(format!(
        "**OpenLens: {}**, {}.{shipped}{days}\n\n{}",
        escape(&words(word), 60),
        escape(&by, 160),
        escape(why, MAX_REASON)
    ))
}

/// Read each recorded issue until a release ships it, find that release,
/// and comment the finding on it. An issue on the project's GitHub
/// repository (or filed there by OpenLens before D-166) is read there; one
/// in another tracker is followed from the closing day the agent recorded
/// ([`follow`]) and gets no comment.
pub async fn hourly<H: Host>(host: &H, p: &Project) {
    let mut all = load(host.meta(), &p.id);
    let gh = host.github(&p.id);
    let followed = |t: &Ticket| {
        t.issue.is_some()
            && match follow(t, gh.as_ref()) {
                Follow::GitHub(_) => waits(t) || to_say(t).is_some(),
                Follow::Agent => waits(t) && t.closed.is_some(),
                Follow::Wait => false,
            }
    };
    if !all.iter().any(followed) {
        return;
    }
    // Read once, and only for a ticket whose issue is closed.
    let mut releases: Option<Vec<(String, String)>> = None;
    for t in &mut all {
        let was = t.clone();
        let Some((n, _)) = t.issue.clone() else {
            continue;
        };
        let on_gh = match follow(t, gh.as_ref()) {
            Follow::GitHub(g) => Some(g),
            Follow::Agent => None,
            Follow::Wait => continue,
        };
        if waits(t) {
            let look = match on_gh {
                Some(g) => read(host, g, n).await.write_on(t),
                None => true,
            };
            if look && t.closed.is_some() {
                if releases.is_none() {
                    releases = Some(seen(host, &p.id).await);
                }
                t.shipped_in = shipped(t, releases.as_deref().unwrap_or_default());
            }
        }
        // Said once per version of the finding, and tried again next hour
        // when GitHub did not take it.
        if let (Some(GitHub { api, repo, token }), Some(v)) = (on_gh, to_say(t))
            && let Some(body) = comment(t)
        {
            let url = format!("{api}/repos/{repo}/issues/{n}/comments");
            if host
                .github_call("POST", &url, token, Some(json!({ "body": body })))
                .await
                .is_ok()
            {
                t.commented = Some(v);
            }
        }
        // At once: a restart during the pass does not comment twice.
        if *t != was {
            let _ = keep(host.meta(), &p.id, &was, t);
        }
    }
}

/// Store what the pass learned of a ticket (it `was`, and is now `t`), on
/// the tickets as they are now: some may have been recorded while GitHub
/// answered.
pub(super) fn keep(meta: &Meta, project: &str, was: &Ticket, t: &Ticket) -> Result<(), String> {
    let close = |x: &Ticket| (x.closed.clone(), x.closed_at.clone(), x.dropped.clone());
    edit(meta, project, |all| {
        let same = |x: &&mut Ticket| x.fp == t.fp && x.created == t.created && x.issue == t.issue;
        if let Some(x) = all.iter_mut().rfind(same) {
            // A closing day recorded meanwhile stays, and a release found
            // for another one is not its.
            if close(x) == close(was) {
                (x.closed, x.closed_at, x.dropped) = close(t);
                if t.shipped_in.is_some() {
                    x.shipped_in.clone_from(&t.shipped_in);
                }
            }
            x.commented = t.commented;
        }
        Ok(())
    })
}

/// The issue `n` as GitHub has it now.
async fn read<H: Host>(host: &H, g: &GitHub, n: u64) -> Issue {
    let url = format!("{}/repos/{}/issues/{n}", g.api, g.repo);
    match host.github_call("GET", &url, &g.token, None).await {
        Ok(v) => Issue::of(&v),
        Err(_) => Issue::Unread,
    }
}
