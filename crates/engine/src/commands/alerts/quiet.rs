//! Quiet hours (#256) and the way a message goes out: a non-urgent alert
//! raised during the project's quiet hours waits in its queue and goes out
//! when they end. With routing (#800 PR 3, D-128), a channel may ignore
//! quiet hours: it gets such a message at once ([`Pass::Quiet`]) and is
//! skipped when the queue is sent ([`Pass::Held`]), so it never gets it
//! twice. Email always waits, as before.

use openlens_meta::Meta;

use super::Settings;
use crate::commands::Host;
use crate::commands::alert_channels::{Message, Pass};
use crate::environments::split_incident_rule;

/// The longest queue of held messages per project.
const MAX_QUEUE: usize = 100;

/// Urgent rules are never held by quiet hours.
fn urgent(rule: &str) -> bool {
    let rule = split_incident_rule(rule).map_or(rule, |(_, c)| c);
    rule == "down" || rule == "cert_expired" || rule == "test" || rule.starts_with("key:")
}

/// Is it within the project's quiet hours now?
fn quiet_now(meta: &Meta, project: &str, s: &Settings) -> bool {
    use chrono::Timelike;
    let Some((a, b)) = s.quiet else { return false };
    let tz = meta
        .project(project)
        .ok()
        .flatten()
        .and_then(|p| p.timezone.parse::<chrono_tz::Tz>().ok())
        .unwrap_or(chrono_tz::UTC);
    let h = u8::try_from(chrono::Utc::now().with_timezone(&tz).hour()).unwrap_or(0);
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
pub async fn notify<H: Host>(
    host: &H,
    project: &str,
    title: &str,
    body: &str,
    rule: &str,
    resolved: bool,
) {
    let meta = host.meta();
    let s = Settings::load(meta, project);
    let mut msg = message(project, title, body, rule, resolved);
    if !urgent(rule) && quiet_now(meta, project, &s) {
        let mut q: Vec<(String, String, String, bool)> = meta
            .project_setting(project, "alert_queue")
            .ok()
            .flatten()
            .and_then(|j| serde_json::from_str(&j).ok())
            .unwrap_or_default();
        if q.len() < MAX_QUEUE {
            q.push((title.to_owned(), body.to_owned(), rule.to_owned(), resolved));
        }
        if let Ok(j) = serde_json::to_string(&q) {
            let _ = meta.set_project_setting(project, "alert_queue", &j);
        }
        msg.pass = Pass::Quiet;
    }
    host.send_alert(&msg).await;
}

/// Send what quiet hours held, once they are over, to email and the
/// channels that respect quiet hours.
pub async fn flush_queue<H: Host>(host: &H, project: &str, s: &Settings) {
    let meta = host.meta();
    if quiet_now(meta, project, s) {
        return;
    }
    let Some(j) = meta.project_setting(project, "alert_queue").ok().flatten() else {
        return;
    };
    let _ = meta.set_project_setting(project, "alert_queue", "");
    let q: Vec<(String, String, String, bool)> = serde_json::from_str(&j).unwrap_or_default();
    for (t, b, r, res) in q {
        let title = format!("{t} (held by quiet hours)");
        let msg = Message {
            pass: Pass::Held,
            ..message(project, &title, &b, &r, res)
        };
        host.send_alert(&msg).await;
    }
}
