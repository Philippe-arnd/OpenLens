//! Standing orders (#1090, D-234): a reaction a person decided before it
//! is needed. An order is a condition, one of the project's alert rules
//! (#1139), and a reaction on one of OpenLens's own objects: turn a flag
//! off, pause a survey, pause the mood check. It never deploys, never
//! rolls back and calls nothing outside OpenLens.
//!
//! There is none by default. Only an admin of every project signed in to
//! the dashboard switches one on, stops it or undoes a run
//! ([`super::Caller::session`]): no token does, not even the automation
//! token. An agent reads them and files `orders.set` as an approval
//! request (D-130).
//!
//! Each order has an end date and a number of runs. [`pass::run`] acts,
//! right after the rules were checked; what it could not read never runs
//! an order. The adapters write the audit entry of a person's change, the
//! pass writes its own.

use openlens_meta::standing_orders::{StandingOrder, StandingOrderRun};
use openlens_meta::{Meta, Project};
use serde::{Deserialize, Serialize};

use super::{Access, Caller, Command, Error, Host, short_hash};
use crate::rules::{Rule, State as RuleState};

mod objects;
pub mod pass;

use objects::Found;
pub use objects::{Choice, choices};

/// What the messages of a run are filed under (`order:<id>`).
pub const PREFIX: &str = "order:";
/// The furthest an order may end, in days.
pub const MAX_DAYS: i64 = 90;
/// The most times an order may run.
pub const MAX_RUNS: i64 = 5;
/// Orders on at once per project.
pub const MAX_ACTIVE: usize = 20;
/// The longest note, in characters.
const MAX_NOTE: usize = 300;

/// What an order does. Every reaction switches something of OpenLens off;
/// none switches anything on.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Reaction {
    /// Turn a feature flag off, for everyone.
    #[default]
    FlagOff,
    /// Pause a survey.
    SurveyPause,
    /// Pause the mood check.
    MoodPause,
}

impl Reaction {
    /// Every reaction.
    pub const ALL: [Self; 3] = [Self::FlagOff, Self::SurveyPause, Self::MoodPause];

    /// Its name.
    #[must_use]
    pub fn as_str(self) -> &'static str {
        match self {
            Self::FlagOff => "flag_off",
            Self::SurveyPause => "survey_pause",
            Self::MoodPause => "mood_pause",
        }
    }

    /// The reaction of a name; none for an unknown one.
    #[must_use]
    pub fn parse(s: &str) -> Option<Self> {
        Self::ALL.into_iter().find(|r| r.as_str() == s)
    }

    /// What it does to `target`, in words: `turn the flag x off`.
    #[must_use]
    pub fn words(self, target: &str) -> String {
        match self {
            Self::FlagOff => format!("turn the flag `{target}` off"),
            Self::SurveyPause => format!("pause the survey `{target}`"),
            Self::MoodPause => "pause the mood check".into(),
        }
    }

    /// The same, once done: `turned the flag x off`.
    #[must_use]
    pub fn done(self, target: &str) -> String {
        match self {
            Self::FlagOff => format!("turned the flag `{target}` off"),
            Self::SurveyPause => format!("paused the survey `{target}`"),
            Self::MoodPause => "paused the mood check".into(),
        }
    }
}

/// Where an order stands.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum State {
    /// It acts the next time its rule fires.
    On,
    /// Its rule is not active or no longer what the person allowed: it
    /// never acts until it is again.
    Blocked,
    /// It ran as many times as allowed.
    UsedUp,
    /// Its end date is past.
    Ended,
    /// A person stopped it, or undid one of its runs.
    Stopped,
}

impl State {
    /// Its words on a page.
    #[must_use]
    pub fn word(self) -> &'static str {
        match self {
            Self::On => "on",
            Self::Blocked => "blocked",
            Self::UsedUp => "used up",
            Self::Ended => "ended",
            Self::Stopped => "stopped",
        }
    }
}

/// One run, as the commands answer it.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct RunView {
    /// Its id, for `orders.undo`.
    pub id: i64,
    /// When (Unix seconds).
    pub at: i64,
    /// What the rule measured.
    pub cause: String,
    /// The change was made; false when it failed.
    pub done: bool,
    /// When a person undid it (Unix seconds).
    pub undone_at: Option<i64>,
    /// It can be undone now: the object is still as the run left it.
    pub can_undo: bool,
}

/// An order, as the commands answer it.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct OrderView {
    /// Its id.
    pub id: String,
    /// Where it stands.
    pub state: State,
    /// The order in one sentence.
    pub words: String,
    /// The key of the alert rule that is its condition.
    pub rule: String,
    /// What it does.
    pub reaction: Reaction,
    /// On what: a flag's or a survey's key; empty for the mood check.
    pub target: String,
    /// Why, in the words of whoever wrote it.
    pub note: String,
    /// When it was switched on (Unix seconds).
    pub created_at: i64,
    /// When it ends (Unix seconds).
    pub ends_at: i64,
    /// The most times it may run.
    pub max_runs: i64,
    /// Its runs, newest first.
    pub runs: Vec<RunView>,
    /// Why it stopped or is blocked.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub why: Option<String>,
}

/// What `orders.list` answers.
#[derive(Debug, Clone, Serialize)]
pub struct Orders {
    /// The orders, newest first, stopped and ended ones included.
    pub orders: Vec<OrderView>,
    /// The most orders on at once.
    pub max: usize,
    /// How one is switched on.
    pub how: &'static str,
}

fn store(e: openlens_meta::MetaError) -> Error {
    Error::Storage(e.to_string())
}

fn day(at: i64) -> String {
    chrono::DateTime::from_timestamp(at, 0)
        .map_or_else(String::new, |t| t.format("%Y-%m-%d").to_string())
}

fn short(s: &str) -> String {
    s.chars().take(80).collect()
}

/// A fingerprint of what a rule fires on: a person allowed that
/// condition, not whatever the rule becomes. Pausing or resuming it, or
/// letting quiet hours hold its message, changes nothing here.
///
/// # Errors
/// The rule cannot be written as JSON.
pub fn seen(rule: &Rule) -> Result<String, Error> {
    let same = Rule {
        state: RuleState::Active,
        paused_until: None,
        urgent: false,
        ..rule.clone()
    };
    serde_json::to_string(&same)
        .map(|j| short_hash(&j))
        .map_err(|e| Error::Storage(e.to_string()))
}

/// The rule `key` of the project; none when it does not exist or cannot
/// be read.
fn rule(meta: &Meta, project: &str, key: &str) -> Result<Option<Rule>, Error> {
    Ok(meta
        .alert_rules(project)
        .map_err(store)?
        .into_iter()
        .find(|r| r.key == key)
        .and_then(|r| Rule::parse(&r.json)))
}

/// Why the order cannot act now, whatever is measured.
fn blocked(rule: Option<&Rule>, o: &StandingOrder, now: i64) -> Option<&'static str> {
    match rule {
        None => Some("its alert rule is gone, or cannot be read"),
        Some(r) if r.state_at(now) != RuleState::Active => Some("its alert rule is not active"),
        Some(r) if seen(r).ok().as_deref() != Some(o.rule_seen.as_str()) => {
            Some("its alert rule changed since an admin allowed it: switch on a new order")
        }
        Some(_) => None,
    }
}

fn state(o: &StandingOrder, used: i64, blocked: bool, now: i64) -> State {
    if o.closed_at.is_some() {
        State::Stopped
    } else if used >= o.max_runs {
        State::UsedUp
    } else if o.ends_at <= now {
        State::Ended
    } else if blocked {
        State::Blocked
    } else {
        State::On
    }
}

/// The orders of a project at `now`, newest first.
///
/// # Errors
/// The store.
pub fn list(meta: &Meta, project: &str, now: i64) -> Result<Vec<OrderView>, Error> {
    let runs: Vec<StandingOrderRun> = meta.standing_order_runs(project).map_err(store)?;
    let rules: Vec<(String, Rule)> = meta
        .alert_rules(project)
        .map_err(store)?
        .into_iter()
        .filter_map(|r| Some((r.key, Rule::parse(&r.json)?)))
        .collect();
    let orders = meta.standing_orders(project).map_err(store)?;
    let mut out = Vec::with_capacity(orders.len());
    for o in orders {
        // A reaction this version does not know is never shown as another.
        let Some(reaction) = Reaction::parse(&o.reaction) else {
            continue;
        };
        let rule = rules.iter().find(|(k, _)| *k == o.rule).map(|(_, r)| r);
        let why = blocked(rule, &o, now);
        let mine: Vec<&StandingOrderRun> = runs.iter().filter(|r| r.order == o.id).collect();
        let used = i64::try_from(mine.len()).unwrap_or(i64::MAX);
        let st = state(&o, used, why.is_some(), now);
        let undoable = |r: &StandingOrderRun| {
            r.done
                && r.undone_at.is_none()
                && r.after_hash.is_some()
                && objects::fingerprint(meta, project, reaction, &o.target)
                    .ok()
                    .flatten()
                    == r.after_hash
        };
        let views = mine
            .iter()
            .map(|r| RunView {
                id: r.id,
                at: r.at,
                cause: r.cause.clone(),
                done: r.done,
                undone_at: r.undone_at,
                can_undo: undoable(r),
            })
            .collect();
        out.push(OrderView {
            words: words(rule, &o, reaction),
            state: st,
            runs: views,
            why: match st {
                State::Stopped => o.closed_why.clone(),
                State::Blocked => why.map(str::to_owned),
                _ => None,
            },
            id: o.id,
            rule: o.rule,
            reaction,
            target: o.target,
            note: o.note,
            created_at: o.created_at,
            ends_at: o.ends_at,
            max_runs: o.max_runs,
        });
    }
    Ok(out)
}

fn times(n: i64) -> String {
    match n {
        1 => "once".into(),
        n => format!("{n} times"),
    }
}

fn words(rule: Option<&Rule>, o: &StandingOrder, reaction: Reaction) -> String {
    let when = rule.map_or_else(
        || format!("the alert rule `{}`", o.rule),
        |r| format!("\"{}\" (alert rule `{}`)", r.words(), o.rule),
    );
    format!(
        "When {when} fires, {}, at most {}, until {} UTC.",
        reaction.words(&o.target),
        times(o.max_runs),
        day(o.ends_at)
    )
}

/// The input of `orders.list`.
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct ListInput {
    /// Project id.
    pub project: String,
}

/// `orders.list`: the project's standing orders and their runs.
pub struct List;

impl Command for List {
    const NAME: &'static str = "orders.list";
    const ACCESS: Access = Access::Read;
    type Input = ListInput;
    type Output = Orders;

    async fn run<H: Host>(host: &H, _: &Caller, i: ListInput) -> Result<Orders, Error> {
        let p = project(host, &i.project).await?;
        Ok(Orders {
            orders: list(host.meta(), &p.id, chrono::Utc::now().timestamp())?,
            max: MAX_ACTIVE,
            how: "Only an admin signed in to the dashboard switches an order on, stops it or undoes a run. Propose one with `request_approval` (command `orders.set`).",
        })
    }
}

async fn project<H: Host>(host: &H, id: &str) -> Result<Project, Error> {
    host.project(id).await.ok_or(Error::NotFound)
}

/// The refusal of anyone but an admin of every project signed in to the
/// dashboard.
///
/// # Errors
/// [`Error::Invalid`] for every other caller, tokens included.
pub fn signed_admin(caller: &Caller) -> Result<(), Error> {
    if caller.session && caller.admin {
        Ok(())
    } else {
        Err(Error::Invalid(
            "only an admin of every project signed in to the dashboard may do this, never a token"
                .into(),
        ))
    }
}

/// The input of `orders.set`.
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct SetInput {
    /// Project id.
    #[serde(default)]
    pub project: String,
    /// The key of an active alert rule: the order acts when it fires.
    pub rule: String,
    /// What to do.
    pub reaction: Reaction,
    /// The flag's or the survey's key; nothing for the mood check.
    #[serde(default)]
    pub target: String,
    /// Days until it ends, from when it is switched on: 1 to
    /// [`MAX_DAYS`].
    pub days: i64,
    /// The most times it may run, 1 to [`MAX_RUNS`].
    #[serde(default = "one")]
    pub max_runs: i64,
    /// Why, in one line.
    #[serde(default)]
    pub note: String,
    /// The fingerprint of the rule as the person sees it ([`seen`]); an
    /// order is refused when the rule changed since. Filled when absent.
    #[serde(default)]
    pub rule_seen: String,
}

fn one() -> i64 {
    1
}

/// An order once checked: its input as it will be stored, and its words.
#[derive(Debug, Clone)]
pub(crate) struct Checked {
    pub(crate) input: SetInput,
    pub(crate) words: String,
}

/// Check an order before it is filed or switched on.
///
/// # Errors
/// [`Error::Invalid`] says what is wrong, for the person.
pub(crate) fn check(meta: &Meta, project: &str, i: &SetInput) -> Result<Checked, Error> {
    let bad = |m: String| Err(Error::Invalid(m));
    let key = i.rule.trim();
    let Some(r) = rule(meta, project, key)? else {
        return bad(format!(
            "rule: no alert rule `{}`; the condition of an order is one of the project's alert rules",
            short(key)
        ));
    };
    let now = chrono::Utc::now().timestamp();
    if r.state_at(now) != RuleState::Active {
        return bad(format!("rule: `{key}` is not active"));
    }
    let fp = seen(&r)?;
    if !i.rule_seen.is_empty() && i.rule_seen != fp {
        return bad(format!(
            "the alert rule `{key}` changed meanwhile; read it again"
        ));
    }
    if !(1..=MAX_DAYS).contains(&i.days) {
        return bad(format!("days: 1 to {MAX_DAYS}"));
    }
    if !(1..=MAX_RUNS).contains(&i.max_runs) {
        return bad(format!("max_runs: 1 to {MAX_RUNS}"));
    }
    let note = i.note.trim();
    if note.chars().count() > MAX_NOTE || note.chars().any(char::is_control) {
        return bad(format!("note: one line of at most {MAX_NOTE} characters"));
    }
    let target = i.target.trim();
    match (i.reaction, target) {
        (Reaction::MoodPause, "") => {}
        (Reaction::MoodPause, _) => return bad("target: the mood check takes none".into()),
        (_, "") => return bad("target: the key of the flag or the survey".into()),
        _ => {
            if objects::find(meta, project, i.reaction, target)? == Found::Missing {
                return bad(format!(
                    "target: no {} `{}`",
                    if i.reaction == Reaction::FlagOff {
                        "flag"
                    } else {
                        "survey"
                    },
                    short(target)
                ));
            }
        }
    }
    Ok(Checked {
        words: format!(
            "Each time \"{}\" (alert rule `{key}`) fires, let OpenLens {} by itself, at most {}, for {} days from your approval. It says so on the alert channels, and you can undo it.",
            r.words(),
            i.reaction.words(target),
            times(i.max_runs),
            i.days
        ),
        input: SetInput {
            project: project.to_owned(),
            rule: key.to_owned(),
            reaction: i.reaction,
            target: target.to_owned(),
            days: i.days,
            max_runs: i.max_runs,
            note: note.to_owned(),
            rule_seen: fp,
        },
    })
}

/// `orders.set`: switch a standing order on. An admin's, signed in to
/// the dashboard; an agent files it as an approval request.
pub struct Set;

impl Command for Set {
    const NAME: &'static str = "orders.set";
    const ACCESS: Access = Access::Admin;
    type Input = SetInput;
    type Output = OrderView;

    async fn run<H: Host>(host: &H, caller: &Caller, i: SetInput) -> Result<OrderView, Error> {
        signed_admin(caller)?;
        let p = project(host, &i.project).await?;
        let meta = host.meta();
        let i = check(meta, &p.id, &i)?.input;
        let now = chrono::Utc::now().timestamp();
        let id = short_hash(&format!(
            "{} {now} {} {} {}",
            host.random_hex(16),
            i.rule,
            i.reaction.as_str(),
            i.target
        ));
        let o = StandingOrder {
            id: id.clone(),
            rule: i.rule,
            rule_seen: i.rule_seen,
            reaction: i.reaction.as_str().to_owned(),
            target: i.target,
            note: i.note,
            created_at: now,
            ends_at: now + i.days * 86_400,
            max_runs: i.max_runs,
            closed_at: None,
            closed_why: None,
        };
        let max = i64::try_from(MAX_ACTIVE).unwrap_or(i64::MAX);
        if !meta.add_standing_order(&p.id, &o, max).map_err(store)? {
            return Err(Error::Invalid(format!(
                "at most {MAX_ACTIVE} standing orders at once; stop one first"
            )));
        }
        view(meta, &p.id, &id, now)
    }
}

fn view(meta: &Meta, project: &str, id: &str, now: i64) -> Result<OrderView, Error> {
    list(meta, project, now)?
        .into_iter()
        .find(|o| o.id == id)
        .ok_or_else(|| Error::Invalid("no such standing order".into()))
}

/// The input of `orders.revoke`.
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct RevokeInput {
    /// Project id.
    pub project: String,
    /// The order's id.
    pub id: String,
}

/// `orders.revoke`: stop an order. What it already changed stays.
pub struct Revoke;

impl Command for Revoke {
    const NAME: &'static str = "orders.revoke";
    const ACCESS: Access = Access::Admin;
    type Input = RevokeInput;
    type Output = OrderView;

    async fn run<H: Host>(host: &H, caller: &Caller, i: RevokeInput) -> Result<OrderView, Error> {
        signed_admin(caller)?;
        let p = project(host, &i.project).await?;
        let meta = host.meta();
        let now = chrono::Utc::now().timestamp();
        if !meta
            .close_standing_order(&p.id, &i.id, now, "stopped by an admin")
            .map_err(store)?
        {
            return Err(Error::Invalid(
                "no such standing order, or it was stopped already".into(),
            ));
        }
        view(meta, &p.id, &i.id, now)
    }
}

/// The input of `orders.undo`.
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct UndoInput {
    /// Project id.
    pub project: String,
    /// The run's id.
    pub run: i64,
}

/// `orders.undo`: switch back on what a run switched off, and stop its
/// order so that it cannot act again. Refused once someone changed the
/// object after the run.
pub struct Undo;

impl Command for Undo {
    const NAME: &'static str = "orders.undo";
    const ACCESS: Access = Access::Admin;
    type Input = UndoInput;
    type Output = OrderView;

    async fn run<H: Host>(host: &H, caller: &Caller, i: UndoInput) -> Result<OrderView, Error> {
        signed_admin(caller)?;
        let p = project(host, &i.project).await?;
        let meta = host.meta();
        let now = chrono::Utc::now().timestamp();
        let order = list(meta, &p.id, now)?
            .into_iter()
            .find(|o| o.runs.iter().any(|r| r.id == i.run))
            .ok_or_else(|| Error::Invalid("no such run".into()))?;
        if !order.runs.iter().any(|r| r.id == i.run && r.can_undo) {
            return Err(Error::Invalid(
                "this run cannot be undone: it was undone already, or someone changed the same thing since. Change it on its own page".into(),
            ));
        }
        // Stopped first: whatever happens next, the order cannot act on
        // what the person switches back on.
        meta.close_standing_order(&p.id, &order.id, now, "an admin undid its run")
            .map_err(store)?;
        objects::switch(meta, &p.id, order.reaction, &order.target, true)?;
        meta.standing_order_undone(&p.id, i.run, now)
            .map_err(store)?;
        view(meta, &p.id, &order.id, now)
    }
}
