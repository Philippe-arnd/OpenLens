//! Next actions (#715, D-114): one queue of findings that the PM and the
//! agents share. The findings of the board (insight cards, the regressed
//! latest release), the `friction` and `unhappy` cards `insights` adds
//! (#1000, #1085), the error groups, the goals missed and
//! the map health errors and the routes slowing down over weeks (#771)
//! are ranked, deduplicated and given a state:
//!
//! `new` → `proposed` → `approved` → `shipped` → `learned`, or `dismissed`,
//! or `needs_evidence` while a person waits for the agent (#1091).
//!
//! The state comes from the data that already exists: a finding with a
//! recorded ticket is `approved`, its issue closed and seen in a release is
//! `shipped`, and once a finding on its ticket says what it did it is
//! `learned` (#1146, D-211). What this module stores is what no other data
//! says: an agent's proposal (a ticket drafted, never posted), a person's
//! approval, and a person's dismissal (hidden for [`DISMISS_DAYS`] days). A finding that leaves the
//! board while `new` leaves the list; one that went further stays until
//! it is learned.
//!
//! An agent proposes ([`Propose`]); a person approves ([`Approve`]). OpenLens
//! files nothing (D-166): the agent files the issue with its own tools and
//! records its link (`tickets.record`), which the hourly pass then
//! follows. Proposing twice, or approving twice, does nothing more.

use std::collections::BTreeMap;

use chrono::NaiveDate;
use openlens_meta::{Meta, Project};
use serde::{Deserialize, Serialize};

use super::learnings::{self, Choice, predictions};
use super::tickets::{self, Draft, Ticket};
use super::{Access, Caller, Command, Error, Host, short_hash};
use crate::board_verdict::Lead;
use crate::goals::Status;
use crate::{Board, ErrorGroup, Filters, Insight};

mod ask_more;
mod inbox;
pub(crate) mod noted;
mod propose;
mod route;
pub use ask_more::{AskInput, AskMore, Asked};
pub use inbox::{Decision, INBOX, Inbox, inbox};
pub use propose::{Case, MAX_OPTIONS, Offer, Propose, ProposeInput, Touches};
pub use route::from_drift;

/// Actions a list gives at most.
pub const MAX_LISTED: usize = 20;
/// Actions a project keeps at most (oldest learned or dismissed dropped
/// first).
pub const MAX_TRACKED: usize = 200;
/// Days a dismissed action stays hidden.
pub const DISMISS_DAYS: i64 = 30;
/// Error groups taken from the Errors page, the most users first.
const ERROR_GROUPS: usize = 5;
/// Longest note or reason kept, in characters.
const MAX_TEXT: usize = 500;

/// Where an action stands.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum State {
    /// Seen, nobody acted on it yet.
    New,
    /// An agent proposes to work on it: its ticket is drafted, not filed.
    Proposed,
    /// A person asked the agent for more before deciding (#1091).
    NeedsEvidence,
    /// A person approved it, or its issue's link is recorded
    /// (`tickets.record`, D-166).
    Approved,
    /// Its issue is closed and a release shipped it.
    Shipped,
    /// A finding on its ticket says what it did (#1146, D-211): the
    /// learning log has it.
    Learned,
    /// A person hid it for [`DISMISS_DAYS`] days.
    Dismissed,
}

impl State {
    /// The lowercase word (`approved`).
    #[must_use]
    pub fn word(self) -> &'static str {
        match self {
            Self::New => "new",
            Self::Proposed => "proposed",
            Self::NeedsEvidence => "needs_evidence",
            Self::Approved => "approved",
            Self::Shipped => "shipped",
            Self::Learned => "learned",
            Self::Dismissed => "dismissed",
        }
    }

    /// The word as a page shows it (`needs evidence`).
    #[must_use]
    pub fn label(self) -> String {
        self.word().replace('_', " ")
    }

    /// The state named `s`.
    #[must_use]
    pub fn parse(s: &str) -> Option<Self> {
        [
            Self::New,
            Self::Proposed,
            Self::NeedsEvidence,
            Self::Approved,
            Self::Shipped,
            Self::Learned,
            Self::Dismissed,
        ]
        .into_iter()
        .find(|x| x.word() == s)
    }
}

/// A finding as it is now, ranked.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Finding {
    /// `finding`, `insight`, `release`, `error`, `goal`, `map`, `route` or
    /// `retire` (the kinds of `tickets.draft`).
    pub kind: String,
    /// The finding within its kind, as `tickets.draft` takes it.
    pub subject: String,
    /// One line.
    pub title: String,
    /// The numbers behind it.
    pub evidence: Vec<String>,
    /// Where to look, as paths of the app (`/p/<id>/errors`).
    pub links: Vec<String>,
    /// How much it matters, 0–1.
    pub impact: f64,
    /// How sure the finding is, 0–1.
    pub confidence: f64,
    /// The app outcomes behind it (#1077, D-171): those its feature
    /// serves, or a goal's KPI's. At equal rank, a finding with some comes
    /// first.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub app_outcomes: Vec<crate::outcomes::Named>,
}

impl Finding {
    /// Impact × confidence.
    #[must_use]
    pub fn rank(&self) -> f64 {
        self.impact * self.confidence
    }
}

/// An agent's proposal: the ticket drafted when it proposed.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Proposal {
    /// Day it was proposed.
    pub day: String,
    /// What the agent plans, in its words.
    #[serde(default)]
    pub note: String,
    /// The ticket, drafted then, not filed.
    pub draft: Draft,
    /// What to choose between, what it advises and what it would touch.
    #[serde(flatten)]
    pub case: Case,
}

/// A person's dismissal.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Dismissal {
    /// Hidden until this day (excluded).
    pub until: String,
    /// Why.
    pub reason: String,
}

/// What a project keeps of an action (`project:<id>:actions`).
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Tracked {
    /// Stable id: the ticket's fingerprint of the finding.
    pub id: String,
    /// The finding as it was last acted on.
    pub finding: Finding,
    /// Day it was first acted on.
    pub since: String,
    /// The agent's proposal.
    #[serde(default)]
    pub proposed: Option<Proposal>,
    /// Day a person approved it.
    #[serde(default)]
    pub approved: Option<String>,
    /// The dismissal, while it lasts or until it is replaced.
    #[serde(default)]
    pub dismissed: Option<Dismissal>,
    /// What a person asked before deciding, until the agent answers.
    #[serde(default)]
    pub asked: Option<Asked>,
}

/// The ticket of an action, as the Tickets page shows it.
#[derive(Debug, Clone, Serialize)]
pub struct TicketLink {
    /// The GitHub issue's address, once filed.
    pub url: Option<String>,
    /// The release that shipped it.
    pub shipped_in: Option<String>,
    /// What the finding on it concludes, with its reason (#1146).
    pub outcome: Option<(String, String)>,
    /// How OpenLens judged the outcome, before 0.19.
    pub method: Option<String>,
}

/// One action of the list.
#[derive(Debug, Clone, Serialize)]
pub struct Action {
    /// Stable id (kind + subject, hashed like a ticket's fingerprint).
    pub id: String,
    /// Where it stands.
    pub state: State,
    /// The finding: kind, subject, title, evidence, links, impact and
    /// confidence.
    #[serde(flatten)]
    pub finding: Finding,
    /// Impact × confidence (D-114).
    pub rank: f64,
    /// Still among the findings now (board, errors, goals, map health).
    pub current: bool,
    /// The agent's proposal: day and note.
    pub proposed: Option<(String, String)>,
    /// The options, the advice and the reach of the proposal (#1091).
    #[serde(flatten)]
    pub case: Case,
    /// What a person asked before deciding: answer with a new proposal.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub asked: Option<Asked>,
    /// The drafted ticket of a proposal, in Markdown, until the issue's
    /// link is recorded: what the agent files.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub draft: Option<String>,
    /// The recorded ticket.
    pub ticket: Option<TicketLink>,
    /// The dismissal, while it lasts.
    pub dismissed: Option<Dismissal>,
}

/// What `actions.next` gives.
#[derive(Debug, Clone, Serialize)]
pub struct NextActions {
    /// The actions, highest rank first (at most [`MAX_LISTED`]).
    pub actions: Vec<Action>,
    /// Actions left out by the limit.
    pub more: usize,
    /// Actions hidden by a dismissal now.
    pub dismissed: usize,
    /// Sources that could not be read, with why: their findings are
    /// missing from the list.
    pub unavailable: Vec<String>,
}

/// The id of a finding: the ticket's fingerprint, so a ticket recorded
/// for the finding belongs to the same action.
#[must_use]
pub fn id_of(project: &str, kind: &str, subject: &str) -> String {
    short_hash(&format!("{project}|{kind}|{subject}"))
}

// Ranking (D-114): rank = impact × confidence, both 0–1, fixed per kind.
//
// | kind    | impact                                      | confidence |
// |---------|---------------------------------------------|------------|
// | release | 1 (everyone on the latest release)          | 0.9        |
// | goal    | 0.8 missed                                  | 0.7        |
// | error   | log10(1 + users) / 3, at most 1             | 0.9        |
// | insight | score / (score + 5)                         | 0.6        |
// | map     | log10(1 + affected) / 8, at most 0.5        | 0.8        |
// | route   | 0.9 for a key action, else 0.7 (#771)       | 0.7        |
//
// At equal rank, a finding linked to an app outcome comes first (#1077).

/// The regressed latest release of `env` (pure).
#[must_use]
pub fn from_lead(pid: &str, env: &str, l: &Lead) -> Finding {
    Finding {
        kind: "release".into(),
        subject: format!("{env}:{}", l.release),
        title: l.headline.clone(),
        evidence: vec![l.evidence.clone(), format!("Next step: {}", l.next_step)],
        links: vec![format!("/p/{pid}/releases?env={env}"), format!("/p/{pid}")],
        impact: 1.0,
        confidence: 0.9,
        app_outcomes: Vec::new(),
    }
}

/// An insight card (pure).
#[must_use]
pub fn from_card(pid: &str, c: &Insight) -> Finding {
    let score = if c.score.is_finite() {
        c.score.max(0.0)
    } else {
        0.0
    };
    Finding {
        kind: "insight".into(),
        subject: format!("{}:{}", c.kind, c.subject),
        title: c.title.clone(),
        evidence: vec![c.evidence.clone(), format!("Next step: {}", c.next_step)],
        // An `unhappy` card's example sessions (#1085) after the board and
        // the replays.
        links: [format!("/p/{pid}"), format!("/p/{pid}/replays")]
            .into_iter()
            .chain(c.sessions.iter().map(|s| format!("/p/{pid}/replays/{s}")))
            .collect(),
        impact: score / (score + 5.0),
        confidence: 0.6,
        app_outcomes: c.app_outcomes.clone(),
    }
}

/// An error group (pure).
#[must_use]
pub fn from_error(pid: &str, g: &ErrorGroup) -> Finding {
    let users = g.users.max(0) as f64;
    Finding {
        kind: "error".into(),
        subject: g.fingerprint.clone(),
        title: format!("Fix: {}", g.sample.chars().take(90).collect::<String>()),
        evidence: vec![format!(
            "{} users, {} sessions, {} times in 30 days; last seen {}",
            g.users, g.sessions, g.count, g.last_seen
        )],
        links: vec![format!("/p/{pid}/errors")],
        impact: ((1.0 + users).log10() / 3.0).min(1.0),
        confidence: 0.9,
        app_outcomes: Vec::new(),
    }
}

/// A KPI value as people read it: a share as a percentage.
fn shown(v: f64, share: bool) -> String {
    if share {
        format!("{:.1}%", v * 100.0)
    } else {
        format!("{v:.2}")
    }
}

/// A goal missed at its deadline; none otherwise (pure).
#[must_use]
pub fn from_goal(pid: &str, r: &super::goals::GoalRow) -> Option<Finding> {
    let impact = match r.state {
        Status::Missed => 0.8,
        _ => return None,
    };
    Some(Finding {
        kind: "goal".into(),
        subject: r.goal.id.clone(),
        title: format!("The goal on {} is {}", r.label, r.status),
        evidence: vec![format!(
            "{} now, target {} by {} ({} days left)",
            r.current
                .map_or_else(|| "—".to_owned(), |v| shown(v, r.share)),
            shown(r.goal.target, r.share),
            r.goal.deadline,
            r.days_left.max(0)
        )],
        links: vec![format!("/p/{pid}/goals")],
        impact,
        confidence: 0.7,
        app_outcomes: r.app_outcomes.clone(),
    })
}

/// A map health finding at the `error` level; none otherwise (pure).
#[must_use]
pub fn from_map(pid: &str, x: &crate::maphealth::Finding) -> Option<Finding> {
    if x.level != "error" {
        return None;
    }
    let affected = x.impact.max(0) as f64;
    Some(Finding {
        kind: "map".into(),
        subject: format!("{}:{}", x.kind, x.feature.as_deref().unwrap_or("")),
        title: format!("Feature map: {}", x.message),
        evidence: vec![x.evidence.clone()],
        links: vec![format!("/p/{pid}/features")],
        impact: ((1.0 + affected).log10() / 8.0).min(0.5),
        confidence: 0.8,
        app_outcomes: Vec::new(),
    })
}

/// The board's findings: the regressed latest release, then the cards
/// (the card of a release that leads as its verdict is left out) (pure).
#[must_use]
pub fn from_board(pid: &str, env: &str, b: &Board) -> Vec<Finding> {
    b.release_lead()
        .map(|l| from_lead(pid, env, &l))
        .into_iter()
        .chain(
            b.ranked_insights()
                .into_iter()
                .map(|(_, c)| from_card(pid, c)),
        )
        .collect()
}

pub(crate) fn load(meta: &Meta, project: &str) -> Vec<Tracked> {
    meta.project_setting(project, "actions")
        .ok()
        .flatten()
        .and_then(|j| serde_json::from_str(&j).ok())
        .unwrap_or_default()
}

/// The records in `json`, before a change. What cannot be read is an
/// error: a change never starts from an empty list.
fn stored(json: Option<&str>) -> Result<Vec<Tracked>, Error> {
    json.filter(|j| !j.is_empty()).map_or_else(
        || Ok(Vec::new()),
        |j| {
            serde_json::from_str(j).map_err(|e| {
                Error::Storage(format!(
                    "the stored actions cannot be read, nothing was changed: {e}"
                ))
            })
        },
    )
}

fn day(s: &str) -> Option<NaiveDate> {
    NaiveDate::parse_from_str(s.get(..10).unwrap_or(s), "%Y-%m-%d").ok()
}

fn hidden(t: &Tracked, today: NaiveDate) -> bool {
    t.dismissed
        .as_ref()
        .and_then(|d| day(&d.until))
        .is_some_and(|until| until > today)
}

/// The newest ticket of each fingerprint.
fn tickets_by_fp(all: &[Ticket]) -> BTreeMap<&str, &Ticket> {
    all.iter().map(|t| (t.fp.as_str(), t)).collect()
}

/// Where an action stands, from its record and its ticket (pure).
#[must_use]
pub fn state_of(t: Option<&Tracked>, ticket: Option<&Ticket>, today: NaiveDate) -> State {
    if t.is_some_and(|t| hidden(t, today)) {
        return State::Dismissed;
    }
    match ticket {
        Some(k) if k.outcome.is_some() => State::Learned,
        Some(k) if k.shipped_in.is_some() => State::Shipped,
        Some(_) => State::Approved,
        None if t.is_some_and(|t| t.approved.is_some()) => State::Approved,
        None if t.is_some_and(|t| t.asked.is_some()) => State::NeedsEvidence,
        None if t.is_some_and(|t| t.proposed.is_some()) => State::Proposed,
        None => State::New,
    }
}

fn action(
    id: String,
    finding: Finding,
    current: bool,
    t: Option<&Tracked>,
    ticket: Option<&Ticket>,
    today: NaiveDate,
) -> Action {
    let state = state_of(t, ticket, today);
    let proposal = t.and_then(|t| t.proposed.as_ref());
    Action {
        rank: finding.rank(),
        id,
        state,
        current,
        proposed: proposal.map(|p| (p.day.clone(), p.note.clone())),
        case: proposal.map(|p| p.case.clone()).unwrap_or_default(),
        asked: t
            .and_then(|t| t.asked.clone())
            .filter(|_| state == State::NeedsEvidence),
        draft: proposal
            .filter(|_| state == State::Proposed || (state == State::Approved && ticket.is_none()))
            .map(|p| p.draft.markdown.clone()),
        ticket: ticket.map(|k| TicketLink {
            url: k.issue.as_ref().map(|i| i.1.clone()),
            shipped_in: k
                .shipped_in
                .as_ref()
                .map(|s| s.split('|').next().unwrap_or("").to_owned()),
            outcome: k.outcome.clone(),
            method: k.method.clone(),
        }),
        dismissed: t
            .and_then(|t| t.dismissed.clone())
            .filter(|_| state == State::Dismissed),
        finding,
    }
}

/// Every action of a project, deduplicated by id and highest rank first,
/// the dismissed ones included (pure): the findings now (a finding seen
/// twice counts once, at its higher rank), the actions acted on that left
/// them, and the filed tickets still being followed. A finding that left
/// while `new` is not there; a learned ticket that never went through
/// this list is in the learning log only.
#[must_use]
pub fn assemble(
    project: &str,
    findings: Vec<Finding>,
    tracked: &[Tracked],
    tickets: &[Ticket],
    today: NaiveDate,
) -> Vec<Action> {
    let by_fp = tickets_by_fp(tickets);
    let by_id: BTreeMap<&str, &Tracked> = tracked.iter().map(|t| (t.id.as_str(), t)).collect();
    let mut now: BTreeMap<String, Finding> = BTreeMap::new();
    for f in findings {
        let id = id_of(project, &f.kind, &f.subject);
        if now.get(&id).is_none_or(|seen| seen.rank() < f.rank()) {
            now.insert(id, f);
        }
    }
    let mut out: Vec<Action> = Vec::new();
    for (id, f) in now {
        let t = by_id.get(id.as_str()).copied();
        let k = by_fp.get(id.as_str()).copied();
        out.push(action(id, f, true, t, k, today));
    }
    for t in tracked {
        if out.iter().any(|a| a.id == t.id) {
            continue;
        }
        let k = by_fp.get(t.id.as_str()).copied();
        out.push(action(
            t.id.clone(),
            t.finding.clone(),
            false,
            Some(t),
            k,
            today,
        ));
    }
    for k in by_fp.values() {
        if k.outcome.is_some() || k.issue.is_none() || out.iter().any(|a| a.id == k.fp) {
            continue;
        }
        let f = Finding {
            kind: k.kind.clone(),
            subject: k.subject.clone(),
            title: k.title.clone(),
            evidence: Vec::new(),
            links: vec![format!("/p/{project}/tickets")],
            impact: 0.0,
            confidence: 0.0,
            app_outcomes: Vec::new(),
        };
        out.push(action(k.fp.clone(), f, false, None, Some(*k), today));
    }
    // At equal rank, a finding linked to an app outcome first (#1077, D-171).
    out.sort_by(|a, b| {
        b.rank
            .total_cmp(&a.rank)
            .then_with(|| {
                a.finding
                    .app_outcomes
                    .is_empty()
                    .cmp(&b.finding.app_outcomes.is_empty())
            })
            .then_with(|| a.id.cmp(&b.id))
    });
    out
}

/// The list: the dismissed actions left out, or only those in `state`
/// when it is given, then the first [`MAX_LISTED`] (pure).
#[must_use]
pub fn list(all: Vec<Action>, state: Option<State>, unavailable: Vec<String>) -> NextActions {
    let dismissed = all.iter().filter(|a| a.state == State::Dismissed).count();
    let mut shown: Vec<Action> = all
        .into_iter()
        .filter(|a| match state {
            Some(s) => a.state == s,
            None => a.state != State::Dismissed,
        })
        .collect();
    let more = shown.len().saturating_sub(MAX_LISTED);
    shown.truncate(MAX_LISTED);
    NextActions {
        actions: shown,
        more,
        dismissed,
        unavailable,
    }
}

/// Keep at most [`MAX_TRACKED`] records: the oldest of those `done`
/// (learned, or whose dismissal ended) go first, then the oldest of the
/// others (pure).
pub fn prune(all: &mut Vec<Tracked>, done: impl Fn(&Tracked) -> bool) {
    while all.len() > MAX_TRACKED {
        let oldest = |pick: &dyn Fn(&Tracked) -> bool| {
            all.iter()
                .enumerate()
                .filter(|(_, t)| pick(t))
                .min_by(|a, b| a.1.since.cmp(&b.1.since))
                .map(|(i, _)| i)
        };
        let Some(i) = oldest(&done).or_else(|| oldest(&|_: &Tracked| true)) else {
            return;
        };
        all.remove(i);
    }
}

/// The findings now, and the sources that could not be read.
async fn findings<H: Host>(host: &H, p: &Project) -> Result<(Vec<Finding>, Vec<String>), Error> {
    // Days in UTC: no reader here (D-137).
    let f = Filters::default();
    let map = host.feature_map(&p.id).await;
    let b = host
        .board(&p.id, &f, map.as_ref().map(|(m, v)| (m, *v)))
        .await
        .map_err(|e| Error::Unavailable(e.to_string()))?;
    let mut out = from_board(&p.id, &f.environment, &b);
    let mut unavailable = Vec::new();
    let src = crate::source(map.as_ref().map(|(m, _)| m));
    let (errors, goals, health, drift, friction, unhappy) = futures::join!(
        crate::error_groups(host.query(), &p.id, &src, &f),
        Box::pin(super::goals::evaluate(host, p, "UTC")),
        async {
            match &map {
                Some((m, _)) => Some(crate::map_health(host.query(), &p.id, m, &f).await),
                None => None,
            }
        },
        crate::routes::drift::find(
            host.query(),
            host.meta(),
            &p.id,
            &f.environment,
            map.as_ref().map(|(m, _)| m),
        ),
        // The `friction` cards `insights` adds to the board's (#1000),
        // over the window `tickets.draft` rebuilds them from.
        Box::pin(super::frictions::try_cards(host, p, None)),
        // And its `unhappy` cards (#1085, D-181), with the same filters.
        Box::pin(crate::unhappy::read::cards(host, p, &f))
    );
    match errors {
        Ok(mut g) => {
            g.sort_by(|a, b| b.users.cmp(&a.users).then(b.sessions.cmp(&a.sessions)));
            out.extend(
                g.iter()
                    .filter(|g| g.users > 0 || g.sessions > 0)
                    .take(ERROR_GROUPS)
                    .map(|g| from_error(&p.id, g)),
            );
        }
        Err(e) => unavailable.push(format!("errors: {e}")),
    }
    match goals {
        Ok(ev) => out.extend(ev.rows.iter().filter_map(|r| from_goal(&p.id, r))),
        Err(e) => unavailable.push(format!("goals: {e}")),
    }
    match health {
        Some(Ok(h)) => out.extend(h.findings.iter().filter_map(|x| from_map(&p.id, x))),
        Some(Err(e)) => unavailable.push(format!("map health: {e}")),
        None => {}
    }
    match drift {
        Ok(d) => out.extend(d.iter().map(|d| from_drift(&p.id, &f.environment, d))),
        Err(e) => unavailable.push(format!("routes: {e}")),
    }
    match friction {
        Ok(cards) => out.extend(cards.iter().map(|c| from_card(&p.id, c))),
        Err(e) => unavailable.push(format!("frictions: {e}")),
    }
    match unhappy {
        Ok((cards, _)) => out.extend(cards.iter().map(|c| from_card(&p.id, c))),
        Err(e) => unavailable.push(format!("unhappy sessions: {e}")),
    }
    // What the agent and the owner concluded and want acted on (#1144).
    match noted::all(host.meta(), &p.id, map.as_ref().map(|(m, _)| m)) {
        Ok(all) => out.extend(all),
        Err(e) => unavailable.push(format!("findings: {e}")),
    }
    // The app outcomes behind each finding (#1077, D-171); a goal's come
    // with its row.
    if let Some((m, _)) = &map {
        for x in out.iter_mut().filter(|x| x.app_outcomes.is_empty()) {
            x.app_outcomes = crate::outcomes::of_finding(m, &x.kind, &x.subject);
        }
    }
    Ok((out, unavailable))
}

async fn project<H: Host>(host: &H, id: &str) -> Result<Project, Error> {
    host.project(id).await.ok_or(Error::NotFound)
}

fn today() -> NaiveDate {
    chrono::Utc::now().date_naive()
}

fn ymd(d: NaiveDate) -> String {
    d.format("%Y-%m-%d").to_string()
}

/// Every action of the project now, with the stored records.
async fn everything<H: Host>(
    host: &H,
    p: &Project,
) -> Result<(Vec<Action>, Vec<Tracked>, Vec<String>), Error> {
    let (found, unavailable) = findings(host, p).await?;
    let tracked = load(host.meta(), &p.id);
    let tickets = tickets::load(host.meta(), &p.id);
    let all = assemble(&p.id, found, &tracked, &tickets, today());
    Ok((all, tracked, unavailable))
}

/// The action `id`, or why there is none.
fn find(all: Vec<Action>, id: &str) -> Result<Action, Error> {
    all.into_iter().find(|a| a.id == id).ok_or_else(|| {
        Error::Invalid("No such action: it is not on the list now (see next_actions).".into())
    })
}

/// Change the record of `a` as it is stored now, not as it was read before
/// the queries: a decision taken meanwhile is kept. Then prune. Gives the
/// record before and after; an error of `edit` stores nothing.
fn change<H: Host>(
    host: &H,
    p: &str,
    a: &Action,
    edit: impl FnOnce(&mut Tracked) -> Result<(), Error>,
) -> Result<(Tracked, Tracked), Error> {
    let tickets = tickets::load(host.meta(), p);
    let by_fp = tickets_by_fp(&tickets);
    let today = today();
    let edited = |json: Option<String>| -> Result<(String, (Tracked, Tracked)), Error> {
        let mut all = stored(json.as_deref())?;
        let was = record(a, &all);
        let mut t = was.clone();
        edit(&mut t)?;
        match all.iter_mut().find(|x| x.id == t.id) {
            Some(x) => *x = t.clone(),
            None => all.push(t.clone()),
        }
        prune(&mut all, |t| {
            (t.dismissed.is_some() && !hidden(t, today))
                || by_fp
                    .get(t.id.as_str())
                    .is_some_and(|k| k.outcome.is_some())
        });
        let json = serde_json::to_string(&all).map_err(|e| Error::Storage(e.to_string()))?;
        Ok((json, (was, t)))
    };
    host.meta()
        .edit_project_setting(p, "actions", edited)
        .map_err(|e| Error::Storage(e.to_string()))?
}

/// The stored record of `a`, or a new one.
fn record(a: &Action, tracked: &[Tracked]) -> Tracked {
    tracked
        .iter()
        .find(|t| t.id == a.id)
        .cloned()
        .unwrap_or_else(|| Tracked {
            id: a.id.clone(),
            finding: a.finding.clone(),
            since: ymd(today()),
            proposed: None,
            approved: None,
            dismissed: None,
            asked: None,
        })
}

fn bounded(s: &str) -> String {
    s.trim().chars().take(MAX_TEXT).collect()
}

/// The input of `actions.next`.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct NextInput {
    /// Project id.
    pub project: String,
    /// Only the actions in this state (`approved`…); without it, every
    /// action but the dismissed ones.
    #[serde(default)]
    pub state: Option<String>,
}

/// `actions.next`: the ranked, deduplicated actions of a project, each
/// with its state. An unknown state is [`Error::Invalid`]; a board that
/// cannot be computed is [`Error::Unavailable`]; another source that
/// cannot be read is named in `unavailable`.
pub struct Next;

impl Command for Next {
    const NAME: &'static str = "actions.next";
    const ACCESS: Access = Access::Read;
    type Input = NextInput;
    type Output = NextActions;

    async fn run<H: Host>(host: &H, _: &Caller, input: NextInput) -> Result<NextActions, Error> {
        let state = match input
            .state
            .as_deref()
            .map(str::trim)
            .filter(|s| !s.is_empty())
        {
            Some(s) => Some(State::parse(s).ok_or_else(|| {
                Error::Invalid(
                    "state is new, proposed, needs_evidence, approved, shipped, learned or dismissed."
                        .into(),
                )
            })?),
            None => None,
        };
        let p = project(host, &input.project).await?;
        let (all, _, unavailable) = everything(host, &p).await?;
        Ok(list(all, state, unavailable))
    }
}

/// The input of `actions.approve`.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ApproveInput {
    /// Project id.
    pub project: String,
    /// The action's id.
    pub id: String,
    /// Accepted and unused since D-166 (it gave the links of the ticket
    /// OpenLens filed); kept so older callers still work.
    #[serde(default)]
    pub host: String,
    /// What the person expects of the change (#1092, D-235).
    #[serde(default)]
    pub prediction: Option<predictions::Prediction>,
}

/// `actions.approve`: a person approves an action, so the agent may file
/// its issue. OpenLens files nothing (D-166): the agent files the issue
/// with its own tools and records its link with `tickets.record`. An
/// action already approved or further is given back unchanged.
pub struct Approve;

impl Command for Approve {
    const NAME: &'static str = "actions.approve";
    const ACCESS: Access = Access::Write;
    type Input = ApproveInput;
    type Output = Action;

    async fn run<H: Host>(host: &H, _: &Caller, input: ApproveInput) -> Result<Action, Error> {
        let p = project(host, &input.project).await?;
        let (all, _, _) = everything(host, &p).await?;
        let a = find(all, &input.id)?;
        let expected = predictions::ready(
            host.meta(),
            &p.id,
            &a.id,
            predictions::Author::Person,
            input.prediction.as_ref(),
        )?;
        if matches!(a.state, State::Approved | State::Shipped | State::Learned) {
            predictions::keep(host.meta(), &p.id, expected.as_ref())?;
            return Ok(a);
        }
        predictions::keep(host.meta(), &p.id, expected.as_ref())?;
        let (was, t) = change(host, &p.id, &a, |t| {
            t.approved = Some(ymd(today()));
            t.dismissed = None;
            t.asked = None;
            Ok(())
        })?;
        let k = tickets::load(host.meta(), &p.id);
        let recorded = tickets_by_fp(&k).get(a.id.as_str()).copied();
        let out = action(
            a.id.clone(),
            a.finding.clone(),
            a.current,
            Some(&t),
            recorded,
            today(),
        );
        learnings::journal(host, &p, &was, &out, Choice::Approved, "").await?;
        Ok(out)
    }
}

/// The input of `actions.dismiss`.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct DismissInput {
    /// Project id.
    pub project: String,
    /// The action's id.
    pub id: String,
    /// Why it is dismissed (required).
    pub reason: String,
}

/// `actions.dismiss`: a person hides an action for [`DISMISS_DAYS`] days.
/// No reason, or no such action, is [`Error::Invalid`].
pub struct Dismiss;

impl Command for Dismiss {
    const NAME: &'static str = "actions.dismiss";
    const ACCESS: Access = Access::Write;
    type Input = DismissInput;
    type Output = Action;

    async fn run<H: Host>(host: &H, _: &Caller, input: DismissInput) -> Result<Action, Error> {
        let reason = bounded(&input.reason);
        if reason.is_empty() {
            return Err(Error::Invalid("Say why it is dismissed.".into()));
        }
        let p = project(host, &input.project).await?;
        let (all, _, _) = everything(host, &p).await?;
        let a = find(all, &input.id)?;
        let today = today();
        let (was, t) = change(host, &p.id, &a, |t| {
            t.dismissed = Some(Dismissal {
                until: ymd(today + chrono::Duration::days(DISMISS_DAYS)),
                reason: reason.clone(),
            });
            // The last word is no: an approval before it does not come back
            // when the dismissal ends (the product memory keeps it).
            t.approved = None;
            t.asked = None;
            Ok(())
        })?;
        let k = tickets::load(host.meta(), &p.id);
        let ticket = tickets_by_fp(&k).get(a.id.as_str()).copied().cloned();
        let out = action(
            a.id.clone(),
            a.finding.clone(),
            a.current,
            Some(&t),
            ticket.as_ref(),
            today,
        );
        learnings::journal(host, &p, &was, &out, Choice::Dismissed, &reason).await?;
        Ok(out)
    }
}

#[cfg(test)]
mod tests;
