//! Next actions (#715, D-114, D-212): one queue of what to act on that the
//! PM and the agents share: the recorded findings whose author gave a
//! priority or a next step (#1144), and the goals missed at their
//! deadline, which the owner set. OpenLens picks nothing and weighs
//! nothing (#1148, D-200): the order is the author's priority. Each has a
//! state:
//!
//! `new` → `proposed` → `approved` → `shipped` → `learned`, or `dismissed`,
//! or `needs_evidence` while a person waits for the agent (#1091).
//!
//! The state comes from the data that already exists: a finding with a
//! recorded ticket is `approved`, its issue closed and seen in a release is
//! `shipped`, and once a finding on its ticket says what it did it is
//! `learned` (#1146, D-211). What this module stores is what no other data
//! says: an agent's proposal (a ticket drafted, never posted), a person's
//! approval, and a person's dismissal (hidden for [`DISMISS_DAYS`] days).
//! A finding closed while `new` leaves the list; one that went further
//! stays until it is learned, and so does what was acted on before
//! findings existed.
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
use crate::analysed::{Analysed, LastAnalysis};
use crate::errors::context::AboutError;
use crate::findings::Priority;
use crate::goals::Status;
use crate::releases::PRODUCTION;
use crate::shares;

mod ask_more;
mod curve;
mod decide;
mod facts;
mod history;
mod inbox;
pub(crate) mod noted;
mod on_feature;
mod on_release;
mod one;
mod predict;
mod propose;
pub(crate) mod removal;
mod route;
mod seen;
mod settled;
mod terms;
mod undo;
mod waiting;
pub use ask_more::{AskInput, AskMore, Asked};
pub use curve::{ActionCurve, Curve, CurveInput, Curves, curves};
use decide::unkept;
pub use decide::{Approve, ApproveInput, Dismiss, DismissInput};
pub use facts::{Fact, Tag};
pub use history::{
    Counts, HISTORY_PAGE, History, HistoryInput, Measured, Outcome, Past, PastDecisions, history,
};
pub use inbox::{Decision, INBOX, Inbox, inbox};
pub use on_feature::waiting_on_features;
pub use on_release::waiting_on_releases;
pub use one::{One, one};
pub use predict::{Predict, PredictInput, Predicted};
pub use propose::{Case, MAX_OPTIONS, Offer, Propose, ProposeInput, Touches};
pub use removal::Removal;
pub use route::from_drift;
pub(crate) use settled::Settled;
pub use terms::Expected;
pub use undo::{Just, Last, Made, Undo, UndoInput, just_decided, just_undone, undoable};
pub use waiting::waiting;

/// Actions a list gives at most.
pub const MAX_LISTED: usize = 20;
/// Actions a project keeps at most (oldest learned or dismissed dropped
/// first).
pub const MAX_TRACKED: usize = 200;
/// Days a dismissed action stays hidden.
pub const DISMISS_DAYS: i64 = 30;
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

/// Something to act on, as it is now.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Finding {
    /// `finding` or `goal`; another kind of `tickets.draft` for what was
    /// ticketed or acted on otherwise.
    pub kind: String,
    /// The finding within its kind, as `tickets.draft` takes it.
    pub subject: String,
    /// One line.
    pub title: String,
    /// The numbers behind it.
    pub evidence: Vec<String>,
    /// The same numbers, to draw (#1321): empty when it keeps none, and for
    /// an account.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub numbers: Vec<Fact>,
    /// Where to look, as paths of the app (`/p/<id>/errors`).
    pub links: Vec<String>,
    /// The priority its author gave; none when they gave none, and for a
    /// goal.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub priority: Option<Priority>,
    /// When the finding was written (RFC 3339).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub written: Option<String>,
    /// The app outcomes behind it (#1077, D-171): those its feature
    /// serves, or a goal's KPI's. At equal priority, one with some comes
    /// first.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub app_outcomes: Vec<crate::outcomes::Named>,
}

impl Finding {
    /// Where it goes: the author's priority (none last), then those linked
    /// to an app outcome (#1077, D-171).
    fn place(&self) -> (u8, bool) {
        (
            self.priority.map_or(3, |p| p as u8),
            self.app_outcomes.is_empty(),
        )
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
    /// The question a person answers with yes (D-383).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub title: Option<String>,
    /// The amount of work, in the agent's words.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub work: Option<String>,
    /// The value it expects of a measure, by a day.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub expected: Option<Expected>,
    /// The feature it asks to remove (D-385).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub removes: Option<Removal>,
    /// The ticket, drafted then, not filed.
    pub draft: Draft,
    /// Made with a token that only reads: one that writes may replace it
    /// (D-255).
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub reader: bool,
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
    /// The last approval or dismissal, and what it replaced (D-382).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub last: Option<Last>,
}

/// The ticket of an action.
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
    /// The finding: kind, subject, title, evidence, links and priority.
    #[serde(flatten)]
    pub finding: Finding,
    /// A mark of what it says now, its proposal included: a decision sends
    /// it back as `seen` (D-325).
    pub mark: String,
    /// Still an open finding, or a goal missed, now.
    pub current: bool,
    /// The agent's proposal: day and note.
    pub proposed: Option<(String, String)>,
    /// The title of the proposal: `title` is the one of the finding.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub proposed_title: Option<String>,
    /// The amount of work the proposal gives.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub work: Option<String>,
    /// The value the proposal expects of a measure, by a day.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub expected: Option<Expected>,
    /// The feature that the proposal asks to remove, with what it cost and
    /// what it gave that day (D-385).
    #[serde(skip_serializing_if = "Option::is_none")]
    pub removes: Option<Removal>,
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
    /// The decision that a person can still undo (D-382).
    #[serde(skip_serializing_if = "Option::is_none")]
    pub last_decision: Option<Made>,
    /// After a decision only: it is stored, and this could not be kept
    /// beside it, with why. A decision that failed is an error instead.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub unkept: Option<String>,
}

/// What `actions.next` gives.
#[derive(Debug, Clone, Serialize)]
pub struct NextActions {
    /// When the app was last analysed, and by whom; none when nobody did
    /// yet. An empty list never means that all is well.
    pub last_analysis: Option<LastAnalysis>,
    /// The actions, by the priority their author gave (at most
    /// [`MAX_LISTED`]).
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

/// A KPI value as people read it: a share as `share` writes it.
fn shown(v: f64, share: Option<impl Fn(f64) -> String>) -> String {
    if let Some(share) = share {
        share(v)
    } else {
        format!("{v:.2}")
    }
}

/// A goal missed at its deadline; none otherwise (pure).
#[must_use]
pub fn from_goal(pid: &str, r: &super::goals::GoalRow) -> Option<Finding> {
    if r.state != Status::Missed {
        return None;
    }
    Some(Finding {
        kind: "goal".into(),
        subject: r.goal.id.clone(),
        title: format!("The goal on {} is {}", r.label, r.status),
        evidence: vec![format!(
            "{} {}, target {} by {}",
            r.current.map_or_else(
                || "—".to_owned(),
                |v| { shown(v, r.share.then_some(|v| shares::beside(v, r.goal.target))) }
            ),
            match &r.goal.ended {
                Some(e) => format!("on its last day, {}", e.day),
                None => "now".to_owned(),
            },
            shown(r.goal.target, r.share.then_some(shares::limit)),
            r.goal.deadline,
        )],
        numbers: facts::of_goal(r),
        links: vec![format!("/p/{pid}/goals")],
        priority: None,
        written: None,
        app_outcomes: r.app_outcomes.clone(),
    })
}

/// The records of the project.
///
/// # Errors
/// They cannot be read: that is not a project without any.
pub(crate) fn read(meta: &Meta, project: &str) -> Result<Vec<Tracked>, Error> {
    let json = meta
        .project_setting(project, "actions")
        .map_err(|e| Error::Storage(e.to_string()))?;
    stored(json.as_deref())
}

/// [`read`], for the *Now* line, which has no way to say that they could not
/// be read: none then.
pub(crate) fn load(meta: &Meta, project: &str) -> Vec<Tracked> {
    read(meta, project).unwrap_or_default()
}

/// The records in `json`, before a change. What cannot be read is an
/// error: a change never starts from an empty list.
fn stored(json: Option<&str>) -> Result<Vec<Tracked>, Error> {
    json.filter(|j| !j.is_empty()).map_or_else(
        || Ok(Vec::new()),
        |j| {
            serde_json::from_str(j)
                .map_err(|e| Error::Storage(format!("the stored actions cannot be read: {e}")))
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
        id,
        state,
        mark: seen::mark(&finding, proposal),
        current,
        proposed: proposal.map(|p| (p.day.clone(), p.note.clone())),
        proposed_title: proposal.and_then(|p| p.title.clone()),
        work: proposal.and_then(|p| p.work.clone()),
        expected: proposal.and_then(|p| p.expected.clone()),
        removes: proposal.and_then(|p| p.removes.clone()),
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
        last_decision: t.and_then(|t| undo::made(t, ticket, today)),
        finding,
        unkept: None,
    }
}

/// Every action of a project, once each and in order: the author's
/// priority, then an app outcome behind it, then the latest written. The
/// dismissed ones are included (pure): the findings now, the actions
/// acted on that left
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
        now.entry(id).or_insert(f);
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
        if settled::left(t, k, today) {
            continue;
        }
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
        let over = k.outcome.is_some() || k.dropped.is_some() || k.issue.is_none();
        if over || out.iter().any(|a| a.id == k.fp) {
            continue;
        }
        let f = Finding {
            kind: k.kind.clone(),
            subject: k.subject.clone(),
            title: k.title.clone(),
            evidence: Vec::new(),
            numbers: Vec::new(),
            links: vec![format!("/p/{project}/actions/{}", k.fp)],
            priority: None,
            written: None,
            app_outcomes: Vec::new(),
        };
        out.push(action(k.fp.clone(), f, false, None, Some(*k), today));
    }
    out.sort_by(|a, b| {
        a.finding
            .place()
            .cmp(&b.finding.place())
            .then_with(|| b.finding.written.cmp(&a.finding.written))
            .then_with(|| a.id.cmp(&b.id))
    });
    out
}

/// The list: the dismissed actions left out, or only those in `state`
/// when it is given, then the first [`MAX_LISTED`] (pure).
#[must_use]
pub fn list(
    all: Vec<Action>,
    state: Option<State>,
    last_analysis: Option<LastAnalysis>,
    unavailable: Vec<String>,
) -> NextActions {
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
        last_analysis,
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

/// What there is to act on now.
struct Now {
    findings: Vec<Finding>,
    /// Production's findings, for when the app was last analysed.
    analysed: Analysed,
    /// The sources that could not be read, with why.
    unavailable: Vec<String>,
}

/// The findings that call for action, and the goals missed. Metadata
/// only, but for the goals' KPIs.
async fn findings<H: Host>(host: &H, p: &Project) -> Now {
    let map = host.feature_map(&p.id).await;
    let mut out = Vec::new();
    let mut unavailable = Vec::new();
    // What the agent and the owner concluded and want acted on (#1144).
    match noted::all(host.meta(), &p.id, map.as_ref().map(|(m, _)| m)) {
        Ok(all) => out.extend(all),
        Err(e) => unavailable.push(format!("findings: {e}")),
    }
    // Days in UTC: no reader here (D-137).
    match Box::pin(super::goals::evaluate(host, p, "UTC")).await {
        Ok(ev) => {
            // A goal that ended does not move: once dismissed or concluded, it
            // is not to act on again (D-381).
            let settled = match Settled::read(host.meta(), &p.id) {
                Ok(s) => Some(s),
                Err(e) => {
                    unavailable.push(format!("goals that ended: {e}"));
                    None
                }
            };
            let past = ev.past.iter().filter(|r| {
                let over = |s: &Settled| s.over(&r.goal.id);
                settled.as_ref().is_some_and(|s| !over(s))
            });
            out.extend(
                ev.rows
                    .iter()
                    .chain(past)
                    .filter_map(|r| from_goal(&p.id, r)),
            );
            unavailable.extend(ev.unread.map(|e| format!("goals: {e}")));
        }
        Err(e) => unavailable.push(format!("goals: {e}")),
    }
    Now {
        findings: out,
        analysed: crate::analysed::read(host.meta(), &p.id, PRODUCTION),
        unavailable,
    }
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
struct Everything {
    all: Vec<Action>,
    tracked: Vec<Tracked>,
    analysed: Analysed,
    unavailable: Vec<String>,
}

async fn everything<H: Host>(host: &H, p: &Project) -> Result<Everything, Error> {
    // Unread, an action decided on would show as new, and one that shipped
    // as one that nobody filed.
    let tracked = read(host.meta(), &p.id)?;
    let now = findings(host, p).await;
    let tickets = tickets::read(host.meta(), &p.id)?;
    let all = assemble(&p.id, now.findings, &tracked, &tickets, today());
    Ok(Everything {
        all,
        tracked,
        analysed: now.analysed,
        unavailable: now.unavailable,
    })
}

/// The open actions about an error group, by its fingerprint: those whose
/// subject it is. From what is stored, without a query.
pub(crate) fn on_errors(meta: &Meta, project: &str) -> Result<BTreeMap<String, AboutError>, Error> {
    let (tracked, tickets) = (read(meta, project)?, tickets::read(meta, project)?);
    let all = assemble(project, Vec::new(), &tracked, &tickets, today());
    Ok(all
        .into_iter()
        .filter(|a| a.finding.kind == "error")
        .filter(|a| {
            matches!(
                a.state,
                State::New | State::Proposed | State::NeedsEvidence | State::Approved
            )
        })
        .map(|a| {
            let about = AboutError {
                id: a.id,
                title: a.finding.title,
                state: a.state,
            };
            (a.finding.subject, about)
        })
        .collect())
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
    let tickets = tickets::read(host.meta(), p)?;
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
        // Nothing is left of it once its only decision is undone.
        all.retain(|x| x.id != t.id || !undo::blank(x));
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
            last: None,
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

/// `actions.next`: the actions of a project, by the priority their author
/// gave, each with its state. An unknown state is [`Error::Invalid`]; a
/// source that cannot be read is named in `unavailable`.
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
        let e = everything(host, &p).await?;
        let last = e.analysed.last_analysis;
        Ok(list(e.all, state, last, e.unavailable))
    }
}

#[cfg(test)]
mod tests;
