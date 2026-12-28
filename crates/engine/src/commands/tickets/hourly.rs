//! The hourly pass over the tickets (#1146, D-211): a schedule, not a
//! command (the server's job calls it). It follows each issue to its close
//! and to the release that shipped it, and comments the finding written on
//! the ticket. It measures nothing and concludes nothing.

use chrono::NaiveDate;
use openlens_meta::Project;
use serde_json::json;

use super::record::{Follow, follow};
use super::{GitHub, Ticket, load, save};
use crate::Filters;
use crate::commands::Host;
use crate::findings::{MAX_REASON, public_byline, words};
use crate::release_write::escape;

/// Whether the ticket still waits for its issue to close or for a release.
/// One OpenLens judged before 0.19 is over.
fn waits(t: &Ticket) -> bool {
    t.shipped_in.is_none() && t.concluded.as_ref().is_none_or(|c| !c.kept)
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

/// Read each recorded issue until it closes, find the release that shipped
/// it, and comment the finding on it. An issue on the project's GitHub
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
    let releases: Vec<(String, String)> = if all.iter().any(|t| followed(t) && waits(t)) {
        let f = Filters::default();
        let map = host.feature_map(&p.id).await;
        host.board(&p.id, &f, map.as_ref().map(|(m, v)| (m, *v)))
            .await
            .map(|b| {
                b.releases
                    .iter()
                    .map(|r| {
                        let day = r.first_seen.get(..10).unwrap_or("").to_owned();
                        (day, r.release.clone())
                    })
                    .collect()
            })
            .unwrap_or_default()
    } else {
        Vec::new()
    };
    let today = chrono::Utc::now().date_naive();
    let mut changed = false;
    for t in &mut all {
        let Some((n, _)) = t.issue.clone() else {
            continue;
        };
        let on_gh = match follow(t, gh.as_ref()) {
            Follow::GitHub(g) => Some(g),
            Follow::Agent => None,
            Follow::Wait => continue,
        };
        if waits(t) {
            if t.closed.is_none()
                && let Some(g) = on_gh
            {
                t.closed = closed_on(host, g, n, today).await;
                changed |= t.closed.is_some();
            }
            if let Some(closed) = t.closed.as_deref() {
                // The oldest release first seen on or after the close.
                t.shipped_in = releases
                    .iter()
                    .filter(|(day, _)| day.as_str() >= closed)
                    .min()
                    .map(|(day, release)| format!("{release}|{day}"));
                changed |= t.shipped_in.is_some();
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
                changed = true;
            }
        }
    }
    if changed {
        save(host.meta(), &p.id, &all);
    }
}

/// The day the issue `n` was closed; none while it is open or cannot be
/// read.
async fn closed_on<H: Host>(host: &H, g: &GitHub, n: u64, today: NaiveDate) -> Option<String> {
    let url = format!("{}/repos/{}/issues/{n}", g.api, g.repo);
    let v = host.github_call("GET", &url, &g.token, None).await.ok()?;
    if v["state"] != "closed" {
        return None;
    }
    let day = v["closed_at"].as_str().and_then(|d| d.get(..10));
    Some(
        day.filter(|d| !d.is_empty())
            .map_or_else(|| today.format("%Y-%m-%d").to_string(), str::to_owned),
    )
}
