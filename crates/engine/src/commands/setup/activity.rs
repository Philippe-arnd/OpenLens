//! What the coding agent did on a project (#805): the timeline of
//! *Setup progress*, its *Now* line, and the agent's own status lines.
//!
//! The timeline is derived, never stored: the project's audit entries
//! whose actor is an API token (the agent, #668), each as a sentence the
//! server writes from the action's name (the entry's detail is never
//! shown), the first-time facts the stores hold (first event and its
//! host, first identified person without a name, first release, first
//! source map), and the agent's status lines (`setup.note`). Only those
//! lines are new rows: plain text, at most [`NOTE_MAX`] characters, the
//! last 20 per project, 7 days (D-131, D-015).

use chrono::{DateTime, TimeZone, Utc};
use serde::{Deserialize, Serialize};

use super::{By, ProjectSetup, project_setup, with_map_coverage};
use crate::commands::{Access, Caller, Command, Error, Host};

/// A status line's longest text, in characters.
pub const NOTE_MAX: usize = 200;
/// A note or an agent's write this recent: the agent is at work.
pub const ACTIVE_MINUTES: i64 = 15;
/// Nothing from the agent for this long: it stopped.
pub const IDLE_MINUTES: i64 = 30;
/// Days of audit entries read.
const DAYS: i64 = 30;
/// Entries the timeline keeps, the newest.
const MAX_ENTRIES: usize = 100;

/// The input of `setup.note`.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct NoteInput {
    /// Project id.
    pub project: String,
    /// What the agent is doing, in one line of plain text.
    pub text: String,
}

/// `setup.note`'s answer.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct NoteSaved {
    /// The line as kept (control characters turned into spaces).
    pub text: String,
    /// Where the person follows along (`/p/{id}/setup`).
    pub watch_url: String,
}

/// The text of a status line as kept: one line, trimmed, 1 to
/// [`NOTE_MAX`] characters.
///
/// # Errors
/// [`Error::Invalid`] when it is empty or too long.
pub fn note_text(raw: &str) -> Result<String, Error> {
    let one_line: String = raw
        .chars()
        .map(|c| if c.is_control() { ' ' } else { c })
        .collect();
    let text = one_line.split_whitespace().collect::<Vec<_>>().join(" ");
    let n = text.chars().count();
    if n == 0 || n > NOTE_MAX {
        return Err(Error::Invalid(format!(
            "a status line is 1 to {NOTE_MAX} characters of plain text (this one has {n})"
        )));
    }
    Ok(text)
}

/// `setup.note`: the agent says what it is doing, in one line, shown on
/// *Setup progress* as its own words. The last 20 per project are kept,
/// for 7 days.
pub struct Note;

impl Command for Note {
    const NAME: &'static str = "setup.note";
    const ACCESS: Access = Access::Write;
    type Input = NoteInput;
    type Output = NoteSaved;

    async fn run<H: Host>(host: &H, _: &Caller, i: NoteInput) -> Result<NoteSaved, Error> {
        let p = host.project(&i.project).await.ok_or(Error::NotFound)?;
        let text = note_text(&i.text)?;
        host.meta()
            .add_setup_note(&p.id, &text)
            .map_err(|e| Error::Storage(e.to_string()))?;
        Ok(NoteSaved {
            text,
            watch_url: format!("/p/{}/setup", p.id),
        })
    }
}

/// The input of `setup.activity`.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ActivityInput {
    /// Project id.
    pub project: String,
}

/// Where an entry comes from.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "lowercase")]
pub enum Kind {
    /// A write of the agent's token, as the server words it.
    Agent,
    /// Something the server saw for the first time.
    Fact,
    /// The agent's own status line: its words, untrusted.
    Note,
}

/// One dated entry of the timeline.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct Entry {
    /// When (Unix seconds).
    pub at: i64,
    /// When, for a person ("29 Nov, 14:03 UTC").
    pub when: String,
    /// Where it comes from.
    pub kind: Kind,
    /// The sentence; for a note, the agent's words.
    pub text: String,
}

/// Where the setup stands now, in one line.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum NowState {
    /// The agent posted a note or wrote in the last 15 minutes.
    Working,
    /// The agent's steps are done or quiet; steps wait for the person.
    Waiting,
    /// Agent steps are left and the agent did nothing for 30 minutes (or
    /// never started on this project).
    Idle,
    /// Between the two: the agent was at work less than 30 minutes ago.
    Quiet,
    /// Every required step is done: the app is wired.
    Done,
}

/// Something that waits for the person.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct ForYou {
    /// What, in a few words.
    pub text: String,
    /// Where it is done.
    pub href: String,
}

/// The *Now* line.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct Now {
    /// Where it stands.
    pub state: NowState,
    /// The agent's last status line, while under 15 minutes old.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub note: Option<String>,
    /// Minutes since the agent's last note or write, if it made one.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub minutes: Option<i64>,
    /// What waits for the person: their required steps not done, the
    /// approvals asked of them.
    pub for_you: Vec<ForYou>,
    /// The first agent step not done, whose prompt to give again.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub agent_step: Option<&'static str>,
}

/// `setup.activity`'s answer.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct Activity {
    /// Project id.
    pub project: String,
    /// What the agent did, oldest first (the newest [`MAX_ENTRIES`]).
    pub entries: Vec<Entry>,
    /// Where it stands now.
    pub now: Now,
    /// A note or an agent's write in the last 15 minutes.
    pub active: bool,
    /// *Setup progress* refreshes itself: the agent is at work, or its
    /// steps are left and it has not stopped (or not started yet); never
    /// once wired.
    pub refresh: bool,
}

/// `setup.activity`: the project's setup timeline and *Now* line.
pub struct GetActivity;

impl Command for GetActivity {
    const NAME: &'static str = "setup.activity";
    const ACCESS: Access = Access::Read;
    type Input = ActivityInput;
    type Output = Activity;

    async fn run<H: Host>(host: &H, _: &Caller, i: ActivityInput) -> Result<Activity, Error> {
        let mut s = project_setup(host, &i.project)?.ok_or(Error::NotFound)?;
        with_map_coverage(host, &mut s).await;
        Ok(project_activity(host, &s, Utc::now()).await)
    }
}

/// A time for a person, in UTC.
fn when(at: i64) -> String {
    Utc.timestamp_opt(at, 0)
        .single()
        .map_or_else(String::new, |t| t.format("%-d %b, %H:%M UTC").to_string())
}

/// The audit's actor is an API token: the agent (#668).
fn by_token(actor: &str) -> bool {
    actor.starts_with("api ")
}

/// The sentence of an agent's write, from the action's name only. The
/// feature map's version is the one number read from the detail, which
/// the server wrote (`version 3`).
#[must_use]
pub fn sentence(action: &str, detail: &str) -> String {
    match action {
        "project.create" => "Created the project".to_owned(),
        "feature_map.save" => {
            let v: String = detail
                .strip_prefix("version ")
                .unwrap_or_default()
                .chars()
                .take_while(char::is_ascii_digit)
                .take(9)
                .collect();
            if v.is_empty() {
                "Pushed the feature map".to_owned()
            } else {
                format!("Pushed the feature map, version {v}")
            }
        }
        "deploys.rotate_hook" => "Made the deploy hook".to_owned(),
        "flag.save" => "Created or changed a feature flag".to_owned(),
        "flag.delete" => "Deleted a feature flag".to_owned(),
        "survey.save" => "Set a survey".to_owned(),
        "survey.delete" => "Deleted a survey".to_owned(),
        "action.propose" => "Asked for your approval of a next action".to_owned(),
        "goal.set" => "Set a goal".to_owned(),
        "goal.change" => "Changed a goal".to_owned(),
        "goal.remove" => "Removed a goal".to_owned(),
        "objective.set" => "Set an objective".to_owned(),
        "alerts.update" => "Changed the alert settings".to_owned(),
        "alert_channels.add" | "alert_channels.update" => "Set an alert channel".to_owned(),
        "alert_channels.test" => "Sent a test alert".to_owned(),
        "environments.set" | "environments.update" | "environments.relabel" => {
            "Set the environments".to_owned()
        }
        "environments.allow" => "Set the hosts allowed to send events".to_owned(),
        "status_page.set" => "Set the status page".to_owned(),
        "uptime.set_target" => "Set an availability target".to_owned(),
        "tickets.target" => "Chose the repository for tickets".to_owned(),
        "ticket.record" => "Recorded the issue filed for a finding".to_owned(),
        "project.update" => "Changed the project's settings".to_owned(),
        "jobs.remove" | "jobs.set_availability" => "Changed a job check-in".to_owned(),
        _ => "Changed the project".to_owned(),
    }
}

/// When the first event came, and from which host: the earliest day's
/// first event.
async fn first_event<H: Host>(host: &H, project: &str) -> Option<(i64, String)> {
    let dir = host
        .data_dir()
        .join("events")
        .join(format!("project={project}"));
    let day = std::fs::read_dir(dir)
        .ok()?
        .take(10_000)
        .filter_map(|e| {
            let name = e.ok()?.file_name().into_string().ok()?;
            let d = name.strip_prefix("date=")?;
            chrono::NaiveDate::parse_from_str(d, "%Y-%m-%d").ok()
        })
        .min()?;
    let midnight = day.and_hms_opt(0, 0, 0)?.and_utc().timestamp();
    let sql = format!(
        "SELECT CAST(timestamp AS VARCHAR) AS at, COALESCE({}, '') AS host FROM events \
         WHERE date = '{day}' ORDER BY timestamp LIMIT 1",
        crate::environments::HOST_SQL
    );
    let Ok(r) = host.query().sql(project, &sql).await else {
        return Some((midnight, String::new()));
    };
    let row = r.rows.first();
    let at = row
        .and_then(|r| crate::text(r, "at"))
        .and_then(|s| {
            let s = s.replace('T', " ");
            chrono::NaiveDateTime::parse_from_str(s.get(..19)?, "%Y-%m-%d %H:%M:%S").ok()
        })
        .map_or(midnight, |t| t.and_utc().timestamp());
    let h = row.and_then(|r| crate::text(r, "host")).unwrap_or_default();
    Some((at, h.chars().take(100).collect()))
}

/// When the first source map was uploaded: its release folder's time.
fn first_source_map<H: Host>(host: &H, project: &str) -> Option<i64> {
    let dir = host
        .data_dir()
        .join("sourcemaps")
        .join(format!("project={project}"));
    std::fs::read_dir(dir)
        .ok()?
        .take(1_000)
        .filter_map(|e| e.ok()?.metadata().ok()?.modified().ok())
        .min()
        .map(|t| DateTime::<Utc>::from(t).timestamp())
}

/// The first-time facts, dated.
async fn facts<H: Host>(host: &H, s: &ProjectSetup) -> Vec<(i64, Kind, String)> {
    let meta = host.meta();
    let mut out = Vec::new();
    if let Some((at, h)) = first_event(host, &s.id).await {
        let text = if h.is_empty() {
            "First event received".to_owned()
        } else {
            format!("First event received, from {h}")
        };
        out.push((at, Kind::Fact, text));
    }
    if let Ok(Some(us)) = meta.first_identified(&s.id) {
        // No name: a person is never shown here (D-015).
        out.push((
            us / 1_000_000,
            Kind::Fact,
            "First person identified".to_owned(),
        ));
    }
    // The first release: a recorded deploy, or one seen in the events
    // (#834), whichever came first.
    let deploy = meta
        .deploys(&s.id, 0)
        .ok()
        .and_then(|d| d.into_iter().next())
        .map(|d| (d.at, d.release.unwrap_or_default()));
    let seen = super::checklist::release_seen(meta, &s.id).filter(|(at, _)| *at > 0);
    let first = match (deploy, seen) {
        (Some(d), Some(e)) => Some(if e.0 < d.0 { e } else { d }),
        (d, e) => d.or(e),
    };
    if let Some((at, release)) = first {
        let text = if release.is_empty() {
            "First release recorded".to_owned()
        } else {
            format!(
                "First release recorded: {}",
                release.chars().take(40).collect::<String>()
            )
        };
        out.push((at, Kind::Fact, text));
    }
    if let Some(at) = first_source_map(host, &s.id) {
        out.push((at, Kind::Fact, "First source map uploaded".to_owned()));
    }
    out
}

/// The timeline and *Now* line of `s`'s project at `now` (`setup.activity`
/// and *Setup progress*, which already holds the checklist). A store that
/// cannot be read leaves its entries out.
pub async fn project_activity<H: Host>(host: &H, s: &ProjectSetup, now: DateTime<Utc>) -> Activity {
    let meta = host.meta();
    let since = (now - chrono::Duration::days(DAYS)).timestamp();
    let audit: Vec<(i64, String)> = meta
        .project_audit(&s.id, since)
        .unwrap_or_default()
        .into_iter()
        .filter(|(_, actor, _, _, _)| by_token(actor))
        .map(|(at, _, _, action, detail)| (at, sentence(&action, &detail)))
        .collect();
    let mut raw: Vec<(i64, Kind, String)> = audit
        .iter()
        .map(|(at, t)| (*at, Kind::Agent, t.clone()))
        .collect();
    // The person's "I sent it to my agent" (#841, step 3): who pressed it
    // is not shown, only when.
    raw.extend(
        meta.project_audit_of(&s.id, since, &["setup.handed"])
            .unwrap_or_default()
            .into_iter()
            .map(|(at, ..)| (at, Kind::Fact, "Prompt sent to the coding agent".to_owned())),
    );
    // What the map covers, on its last push.
    if let Some(words) = super::checklist::covered(s)
        && let Some(e) = raw
            .iter_mut()
            .rev()
            .find(|e| e.2.starts_with("Pushed the feature map"))
    {
        e.2 = format!("{} · {words}", e.2);
    }
    let notes = meta.setup_notes(&s.id).unwrap_or_default();
    raw.extend(notes.iter().map(|(at, b)| (*at, Kind::Note, b.clone())));
    raw.extend(facts(host, s).await);
    raw.sort_by_key(|e| e.0);
    let skip = raw.len().saturating_sub(MAX_ENTRIES);
    let entries: Vec<Entry> = raw
        .into_iter()
        .skip(skip)
        .map(|(at, kind, text)| Entry {
            at,
            when: when(at),
            kind,
            text,
        })
        .collect();

    let token_used = meta
        .api_tokens()
        .unwrap_or_default()
        .iter()
        .filter_map(|t| t.last_used.as_deref())
        .filter_map(|at| DateTime::parse_from_rfc3339(at).ok())
        .map(|t| t.timestamp())
        .max();
    let last_note = notes.last().map(|(at, b)| (*at, b.clone()));
    let last_write = audit.last().map(|(at, _)| *at);
    let pending = crate::commands::actions::load(meta, &s.id)
        .iter()
        .filter(|t| t.proposed.is_some() && t.approved.is_none())
        // Dismissed, or waiting for the agent's answer (#1091).
        .filter(|t| t.dismissed.is_none() && t.asked.is_none())
        .count();
    now_line(Signals {
        s,
        now: now.timestamp(),
        last_note,
        last_write,
        token_used,
        pending,
        entries,
    })
}

/// What the *Now* line is read from.
struct Signals<'a> {
    s: &'a ProjectSetup,
    now: i64,
    last_note: Option<(i64, String)>,
    last_write: Option<i64>,
    token_used: Option<i64>,
    pending: usize,
    entries: Vec<Entry>,
}

/// The *Now* line and whether the page refreshes (pure).
fn now_line(g: Signals<'_>) -> Activity {
    let s = g.s;
    let mins = |at: i64| (g.now - at).max(0) / 60;
    let note = g
        .last_note
        .as_ref()
        .filter(|(at, _)| mins(*at) < ACTIVE_MINUTES)
        .map(|(_, b)| b.clone());
    // At work: a note or a write on this project. Stopped: not even a
    // call with a token (verify, onboarding) for 30 minutes.
    let wrote = [g.last_note.as_ref().map(|n| n.0), g.last_write]
        .into_iter()
        .flatten()
        .max();
    let minutes = wrote.map(mins);
    let active = minutes.is_some_and(|m| m < ACTIVE_MINUTES);
    let sign = wrote.max(g.token_used);
    let idle = sign.map(mins).is_none_or(|m| m >= IDLE_MINUTES);
    // Never started: the page waits for the agent's first step (#799).
    let never = sign.is_none();
    let mut for_you: Vec<ForYou> = s
        .steps
        .iter()
        .filter(|st| st.required && !st.done && st.by == By::Human)
        .map(|st| ForYou {
            text: st.label.to_owned(),
            href: if st.key == "alerts" {
                format!("/p/{}/settings/alerts", s.id)
            } else {
                format!("/p/{}/setup#step-{}", s.id, st.key)
            },
        })
        .collect();
    if g.pending > 0 {
        for_you.push(ForYou {
            text: format!("{} approval request(s) from your agent", g.pending),
            href: format!("/p/{}/actions", s.id),
        });
    }
    let agent_step = s
        .steps
        .iter()
        .find(|st| st.required && !st.done && st.by == By::Agent)
        .map(|st| st.key);
    let state = if s.complete() && g.pending == 0 {
        NowState::Done
    } else if active {
        NowState::Working
    } else if !for_you.is_empty() && (agent_step.is_none() || !idle) {
        NowState::Waiting
    } else if agent_step.is_some() && idle {
        NowState::Idle
    } else if agent_step.is_some() {
        NowState::Quiet
    } else {
        NowState::Waiting
    };
    let refresh = state != NowState::Done && (active || (agent_step.is_some() && (!idle || never)));
    Activity {
        project: s.id.clone(),
        entries: g.entries,
        now: Now {
            state,
            note,
            minutes,
            for_you,
            agent_step,
        },
        active,
        refresh,
    }
}

#[cfg(test)]
mod tests;
