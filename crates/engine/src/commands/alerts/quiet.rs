//! Quiet hours (#256) and the way a message goes out: a non-urgent alert
//! raised during the project's quiet hours waits in its queue and goes out
//! when they end. With routing (#800 PR 3, D-128), a channel may ignore
//! quiet hours: it gets such a message at once ([`Pass::Quiet`]) and is
//! skipped when the queue is sent ([`Pass::Held`]), so it never gets it
//! twice. Email always waits, as before.

use super::Settings;
use crate::commands::Host;
use crate::commands::alert_channels::{Message, Pass};
use crate::environments::split_incident_rule;
use crate::rules::upgrade::{Held, still_sent};

/// The longest queue of held messages per project.
const MAX_QUEUE: usize = 100;

/// Urgent rules are never held by quiet hours, nor is what a standing
/// order changed (#1090).
fn urgent(rule: &str) -> bool {
    let rule = split_incident_rule(rule).map_or(rule, |(_, c)| c);
    matches!(rule, "down" | "cert_expired" | "test")
        || rule.starts_with(crate::commands::orders::PREFIX)
}

/// Is it within the project's quiet hours now? Hours are UTC: a project
/// owns no time zone, and its channels reach a team in many (D-137).
fn quiet_now(s: &Settings) -> bool {
    use chrono::Timelike;
    let Some((a, b)) = s.quiet else { return false };
    let h = u8::try_from(chrono::Utc::now().hour()).unwrap_or(0);
    if a < b {
        (a..b).contains(&h)
    } else {
        h >= a || h < b
    }
}

/// The message as the host sends it.
fn message(project: &str, title: &str, body: &str, rule: &str, resolved: bool) -> Message {
    Message {
        project: project.to_owned(),
        title: title.to_owned(),
        body: body.to_owned(),
        rule: rule.to_owned(),
        resolved,
        pass: Pass::Now,
    }
}

/// Send one message, unless it is non-urgent and quiet hours hold it:
/// then it waits in the project's queue and goes out when they end, and
/// only the channels that ignore quiet hours get it now.
///
/// Says whether it is on its way: a channel took it or is tried again, or
/// it waits for the end of quiet hours.
pub async fn notify<H: Host>(
    host: &H,
    project: &str,
    title: &str,
    body: &str,
    rule: &str,
    resolved: bool,
) -> bool {
    let meta = host.meta();
    let s = Settings::load(meta, project);
    let mut waits = false;
    let mut msg = message(project, title, body, rule, resolved);
    let urgent = urgent(rule) || crate::rules::pass::urgent(meta, project, rule);
    if !urgent && quiet_now(&s) {
        let mut q: Vec<(String, String, String, bool)> = meta
            .project_setting(project, "alert_queue")
            .ok()
            .flatten()
            .and_then(|j| serde_json::from_str(&j).ok())
            .unwrap_or_default();
        let room = q.len() < MAX_QUEUE;
        if room {
            q.push((title.to_owned(), body.to_owned(), rule.to_owned(), resolved));
        }
        if let Ok(j) = serde_json::to_string(&q) {
            let stored = meta.set_project_setting(project, "alert_queue", &j);
            waits = room && stored.is_ok();
        }
        msg.pass = Pass::Quiet;
    }
    let sent = host.send_alert(&msg).await;
    waits || sent.iter().any(|d| d.error.is_none() || d.retrying)
}

/// Send what quiet hours held, once they are over, to email and the
/// channels that respect quiet hours. What an alert stopped by an upgrade
/// left there is dropped (#1143), even when the upgrade step failed.
pub async fn flush_queue<H: Host>(host: &H, project: &str, s: &Settings) {
    let meta = host.meta();
    if quiet_now(s) {
        return;
    }
    let Some(j) = meta.project_setting(project, "alert_queue").ok().flatten() else {
        return;
    };
    let q: Vec<Held> = serde_json::from_str(&j).unwrap_or_default();
    // Not known now: it stays, and is tried again a minute later.
    let Ok(q) = still_sent(meta, project, q) else {
        return;
    };
    let _ = meta.set_project_setting(project, "alert_queue", "");
    for (t, b, r, res) in q {
        let title = format!("{t} (held by quiet hours)");
        let msg = Message {
            pass: Pass::Held,
            ..message(project, &title, &b, &r, res)
        };
        host.send_alert(&msg).await;
    }
}
