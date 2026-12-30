//! Alert rules as commands (#1139, D-201): list them, set one, pause,
//! remove, read its history and undo a change. An agent with a write
//! token acts alone: every change keeps its author, its reason and the
//! value before, so the owner sees it and goes back in one call. The
//! adapters write the audit entry and say who acts (`by`).

use openlens_meta::Meta;
use openlens_meta::alert_rules::{AlertRuleChange, NewChange};
use serde::{Deserialize, Serialize};
use serde_json::{Map, Value};

use super::{Access, Caller, Command, Error, Host};
use crate::rules::drafts::{Draft, Drafts, propose};
use crate::rules::gauge::{Gauge, gauge};
use crate::rules::pass::Check;
use crate::rules::replay::{Replay, replay};
use crate::rules::{MAX_RULES, PREFIX, Rule, State, check_key, incident, key_of};

mod decline;
pub use decline::{Decline, DeclineInput, Declined, agreed, declined};

/// Rules stored per project at most, dismissed drafts included.
const MAX_STORED: usize = 2 * MAX_RULES;
/// Longest reason, in characters.
pub const MAX_REASON: usize = 500;
/// Changes `rules.history` answers at most.
const MAX_HISTORY: i64 = 50;
/// How far ahead a pause may end.
const MAX_PAUSE_DAYS: i64 = 366;

/// A rule as the commands answer it.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct RuleView {
    /// Its key.
    pub key: String,
    /// Where it stands now: `draft`, `active`, `paused` or `dismissed`.
    pub state: State,
    /// The rule in plain words.
    pub words: String,
    /// Its fields, as `rules.set` takes them.
    pub rule: Rule,
    /// When it last changed (Unix seconds).
    pub updated_at: i64,
    /// Who changed it last.
    pub by: String,
    /// Why.
    pub reason: String,
    /// What its last check said; none before the first one.
    pub check: Option<Check>,
    /// How close its last check was to its limit.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub gauge: Option<Gauge>,
    /// Why there is no gauge, in words.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub no_gauge: Option<String>,
    /// When it last fired (Unix seconds), if it did.
    pub last_fired: Option<i64>,
    /// It fires now.
    pub firing: bool,
}

/// What `rules.list` answers.
#[derive(Debug, Clone, Serialize)]
pub struct Rules {
    /// The rules, by key.
    pub rules: Vec<RuleView>,
    /// The keys of those that cannot be read: nothing checks them, so they
    /// warn of nothing (D-327).
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub unreadable: Vec<String>,
    /// The most rules a project may have.
    pub max: usize,
    /// The project said that it wants no rule (`rules.decline`).
    #[serde(skip_serializing_if = "Option::is_none")]
    pub declined: Option<Declined>,
}

/// One field a change moved.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct Moved {
    /// The field.
    pub field: String,
    /// Its value before.
    pub before: Value,
    /// Its value after.
    pub after: Value,
}

/// A change of a rule, as `rules.history` answers it.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct ChangeView {
    /// Its id, for `rules.restore`.
    pub id: i64,
    /// The rule's key.
    pub key: String,
    /// When (Unix seconds).
    pub at: i64,
    /// Who.
    pub by: String,
    /// What was done.
    pub action: String,
    /// Why.
    pub reason: String,
    /// The rule before, in words; none when it did not exist.
    pub before: Option<String>,
    /// The rule after, in words; none when it was removed.
    pub after: Option<String>,
    /// The fields that moved.
    pub moved: Vec<Moved>,
}

fn store(e: openlens_meta::MetaError) -> Error {
    Error::Storage(e.to_string())
}

/// The keys of the rules of a project that cannot be read.
///
/// # Errors
/// The store.
pub fn unreadable(meta: &Meta, project: &str) -> Result<Vec<String>, Error> {
    let mut all = meta.alert_rules(project).map_err(store)?;
    all.retain(|r| Rule::parse(&r.json).is_none());
    Ok(all.into_iter().map(|r| r.key).collect())
}

/// The rules of a project that can be read, by key, at `now`.
///
/// # Errors
/// The store.
pub fn list<H: Host>(host: &H, project: &str, now: i64) -> Result<Vec<RuleView>, Error> {
    let meta = host.meta();
    let changes = meta.alert_rules_last_change(project).map_err(store)?;
    let fired = meta.incidents_by_rule(project, PREFIX).map_err(store)?;
    Ok(meta
        .alert_rules(project)
        .map_err(store)?
        .into_iter()
        .filter_map(|r| {
            let rule = Rule::parse(&r.json)?;
            let last = changes.iter().find(|c| c.key == r.key);
            let mine: Vec<&(String, i64, bool)> = fired
                .iter()
                .filter(|(name, _, _)| key_of(name) == Some(r.key.as_str()))
                .collect();
            let state = rule.state_at(now);
            let check: Option<Check> = r
                .check
                .as_deref()
                .and_then(|c| serde_json::from_str(c).ok());
            let (gauge, no_gauge) = match gauge(&rule, state, check.as_ref()) {
                Ok(g) => (Some(g), None),
                Err(why) => (None, Some(why)),
            };
            Some(RuleView {
                state,
                words: rule.words(),
                updated_at: r.updated_at,
                by: last.map(|c| c.author.clone()).unwrap_or_default(),
                reason: last.map(|c| c.reason.clone()).unwrap_or_default(),
                check,
                gauge,
                no_gauge,
                last_fired: mine.iter().map(|x| x.1).max(),
                firing: mine.iter().any(|x| x.2),
                key: r.key,
                rule,
            })
        })
        .collect())
}

fn view<H: Host>(host: &H, project: &str, key: &str, now: i64) -> Result<RuleView, Error> {
    list(host, project, now)?
        .into_iter()
        .find(|r| r.key == key)
        .ok_or_else(|| unknown(key))
}

fn unknown(key: &str) -> Error {
    Error::Invalid(format!(
        "no alert rule `{}`",
        key.chars().take(80).collect::<String>()
    ))
}

/// The stored rule `key` and its JSON.
fn stored<H: Host>(host: &H, project: &str, key: &str) -> Result<Option<(Rule, String)>, Error> {
    host.meta()
        .alert_rules(project)
        .map_err(store)?
        .into_iter()
        .find(|r| r.key == key)
        .map(|r| {
            Rule::parse(&r.json)
                .map(|x| (x, r.json))
                .ok_or_else(|| {
                    Error::Storage(
                        "the stored rule cannot be read, and nothing checks it: remove it, then set it again"
                            .into(),
                    )
                })
        })
        .transpose()
}

/// Who acts and why, checked.
struct Act<'a> {
    by: String,
    reason: String,
    action: &'a str,
}

impl<'a> Act<'a> {
    fn new(by: &str, reason: &str, action: &'a str) -> Result<Self, Error> {
        let reason = reason.trim();
        if reason.is_empty() {
            return Err(Error::Invalid(
                "reason: say why, for whoever reads the history".into(),
            ));
        }
        if reason.chars().count() > MAX_REASON || reason.chars().any(char::is_control) {
            return Err(Error::Invalid(format!(
                "reason: one line of at most {MAX_REASON} characters"
            )));
        }
        let by: String = by.trim().chars().take(200).collect();
        Ok(Self {
            by: if by.is_empty() { "unknown".into() } else { by },
            reason: reason.to_owned(),
            action,
        })
    }
}

/// The parts of a rule that decide what it fires on. Its state is not one:
/// a pause that is over is still stored as one.
fn watched(r: &Rule) -> Rule {
    Rule {
        state: State::Active,
        urgent: false,
        wait_minutes: 0,
        paused_until: None,
        ..r.clone()
    }
}

/// Store `after` over `before` with its line of history, and close
/// without a message the incident of a rule that no longer watches the
/// same thing.
fn change<H: Host>(
    host: &H,
    project: &str,
    key: &str,
    before: Option<&(Rule, String)>,
    after: Option<&Rule>,
    act: &Act<'_>,
) -> Result<(), Error> {
    let now = chrono::Utc::now().timestamp();
    let meta = host.meta();
    if let Some(r) = after {
        r.validate().map_err(Error::Invalid)?;
    }
    // A new rule, or a dismissed draft taken back, counts.
    let back = before.is_some_and(|(r, _)| r.state == State::Dismissed)
        && after.is_some_and(|r| r.state != State::Dismissed);
    if back || (before.is_none() && after.is_some()) {
        let all = meta.alert_rules(project).map_err(store)?;
        let kept = all
            .iter()
            .filter(|r| Rule::parse(&r.json).is_none_or(|x| x.state != State::Dismissed))
            .count();
        let dismissed = after.is_some_and(|r| r.state == State::Dismissed);
        if (!dismissed && kept >= MAX_RULES) || (!back && all.len() >= MAX_STORED) {
            return Err(Error::Invalid(format!(
                "at most {MAX_RULES} alert rules; remove one first"
            )));
        }
    }
    let json = after
        .map(serde_json::to_string)
        .transpose()
        .map_err(|e| Error::Storage(e.to_string()))?;
    let done = meta
        .change_alert_rule(
            project,
            key,
            &NewChange {
                at: now,
                author: &act.by,
                action: act.action,
                reason: &act.reason,
                before: before.map(|(_, j)| j.as_str()),
                after: json.as_deref(),
            },
        )
        .map_err(store)?;
    if !done {
        return Err(Error::Invalid(
            "this rule changed meanwhile; read it again, then retry".into(),
        ));
    }
    let same = match (before, after) {
        (Some((b, _)), Some(a)) => {
            let on = |r: &Rule| r.state_at(now) == State::Active;
            on(a) && on(b) && watched(b) == watched(a)
        }
        _ => false,
    };
    if !same {
        let why = match after.map(|r| r.state) {
            None => "closed: the rule was removed",
            Some(State::Paused) => "closed: the rule was paused",
            Some(_) => "closed: the rule was changed",
        };
        meta.close_rule_incidents(project, &incident(key), now, why)
            .map_err(store)?;
    }
    Ok(())
}

/// A project, for `rules.list`.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ListInput {
    /// Project id.
    pub project: String,
}

/// `rules.list`: every rule of the project, drafts and paused ones
/// included, with its last check and who last changed it.
pub struct List;

impl Command for List {
    const NAME: &'static str = "rules.list";
    const ACCESS: Access = Access::Read;
    type Input = ListInput;
    type Output = Rules;

    async fn run<H: Host>(host: &H, _: &Caller, input: ListInput) -> Result<Rules, Error> {
        let p = host.project(&input.project).await.ok_or(Error::NotFound)?;
        Ok(Rules {
            rules: list(host, &p.id, chrono::Utc::now().timestamp())?,
            unreadable: unreadable(host.meta(), &p.id)?,
            max: MAX_RULES,
            declined: declined(host.meta(), &p.id),
        })
    }
}

/// The input of `rules.set`.
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
#[serde(default)]
pub struct SetInput {
    /// Project id.
    pub project: String,
    /// The rule's key; a new one creates the rule.
    pub key: String,
    /// The fields to change, over the stored rule: the others keep their
    /// value, `null` clears one (not `state`). A new rule is active unless
    /// `state` says `draft`.
    pub fields: Map<String, Value>,
    /// Why.
    pub reason: String,
    /// Who (set by the adapter).
    pub by: String,
}

/// `fields` over `rule`.
fn overlay(rule: &Rule, fields: &Map<String, Value>) -> Result<Rule, Error> {
    let bad = |e: serde_json::Error| Error::Invalid(e.to_string());
    let mut v = serde_json::to_value(rule).map_err(bad)?;
    if let Some(o) = v.as_object_mut() {
        for (k, x) in fields {
            if x.is_null() {
                // Back to its default; an unknown field is still refused.
                if o.remove(k).is_none() {
                    return Err(Error::Invalid(format!(
                        "unknown field `{}`",
                        k.chars().take(40).collect::<String>()
                    )));
                }
            } else {
                o.insert(k.clone(), x.clone());
            }
        }
    }
    serde_json::from_value::<Rule>(v)
        .map(Rule::normalized)
        .map_err(bad)
}

/// `rules.set`: create a rule or change some of its fields.
pub struct Set;

impl Command for Set {
    const NAME: &'static str = "rules.set";
    const ACCESS: Access = Access::Write;
    type Input = SetInput;
    type Output = RuleView;

    async fn run<H: Host>(host: &H, _: &Caller, input: SetInput) -> Result<RuleView, Error> {
        let p = host.project(&input.project).await.ok_or(Error::NotFound)?;
        let key = input.key.trim();
        check_key(key).map_err(Error::Invalid)?;
        if input
            .fields
            .get("paused_until")
            .is_some_and(|v| !v.is_null())
        {
            return Err(Error::Invalid(
                "paused_until: pause the rule instead (rules.pause)".into(),
            ));
        }
        // Cleared, it would be a draft, which stops watching.
        if input.fields.get("state").is_some_and(Value::is_null) {
            return Err(Error::Invalid(
                "state: draft or active here; leave it out to keep what it is".into(),
            ));
        }
        let now = chrono::Utc::now().timestamp();
        let before = stored(host, &p.id, key)?;
        let base = before.as_ref().map_or_else(
            || Rule {
                state: State::Active,
                ..Rule::default()
            },
            |(r, _)| r.clone(),
        );
        let mut rule = overlay(&base, &input.fields)?;
        let asked = input.fields.get("state").and_then(Value::as_str);
        match asked {
            Some("paused") => {
                return Err(Error::Invalid(
                    "state: pause the rule instead (rules.pause)".into(),
                ));
            }
            Some("dismissed") => {
                return Err(Error::Invalid(
                    "state: draft or active here; a draft is dismissed with rules.dismiss".into(),
                ));
            }
            _ => {}
        }
        // A pause that ended is over: a later change does not bring it
        // back.
        rule.state = rule.state_at(now);
        if rule.state != State::Paused {
            rule.paused_until = None;
        }
        if before.as_ref().is_some_and(|(b, _)| *b == rule) {
            return view(host, &p.id, key, now);
        }
        let was = before.as_ref().map(|(b, _)| b.state_at(now));
        let action = match (was, rule.state) {
            (None, _) => "create",
            (Some(State::Draft | State::Dismissed), State::Active) => "accept",
            (Some(State::Paused), State::Active) => "resume",
            _ => "change",
        };
        let act = Act::new(&input.by, &input.reason, action)?;
        change(host, &p.id, key, before.as_ref(), Some(&rule), &act)?;
        view(host, &p.id, key, now)
    }
}

/// The input of `rules.pause`.
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
#[serde(default)]
pub struct PauseInput {
    /// Project id.
    pub project: String,
    /// The rule's key.
    pub key: String,
    /// End of the pause: RFC 3339, or `YYYY-MM-DD HH:MM` in the caller's
    /// zone; or give `minutes`. Neither: until it is resumed.
    pub until: Option<String>,
    /// Length of the pause, in minutes.
    pub minutes: Option<u32>,
    /// Why.
    pub reason: String,
    /// Who (set by the adapter).
    pub by: String,
}

/// `rules.pause`: stop a rule, until a time or until it is resumed.
pub struct Pause;

impl Command for Pause {
    const NAME: &'static str = "rules.pause";
    const ACCESS: Access = Access::Write;
    type Input = PauseInput;
    type Output = RuleView;

    async fn run<H: Host>(host: &H, c: &Caller, input: PauseInput) -> Result<RuleView, Error> {
        let p = host.project(&input.project).await.ok_or(Error::NotFound)?;
        let now = chrono::Utc::now().timestamp();
        let before = stored(host, &p.id, &input.key)?.ok_or_else(|| unknown(&input.key))?;
        if !matches!(before.0.state_at(now), State::Active | State::Paused) {
            return Err(Error::Invalid("only an active rule is paused".into()));
        }
        let until = match (
            input.until.as_deref().filter(|u| !u.trim().is_empty()),
            input.minutes,
        ) {
            (Some(_), Some(_)) => {
                return Err(Error::Invalid("give until or minutes, not both".into()));
            }
            (Some(u), None) => {
                let tz =
                    c.tz.clone()
                        .filter(|t| t.parse::<chrono_tz::Tz>().is_ok())
                        .unwrap_or_else(|| "UTC".to_owned());
                Some(super::maintenance::parse_time(u, &tz, now).map_err(Error::Invalid)?)
            }
            (None, Some(m)) => Some(now + i64::from(m) * 60),
            (None, None) => None,
        };
        if until.is_some_and(|t| t <= now || t > now + MAX_PAUSE_DAYS * 86_400) {
            return Err(Error::Invalid(
                "a pause ends later than now, within a year".into(),
            ));
        }
        let rule = Rule {
            state: State::Paused,
            paused_until: until,
            ..before.0.clone()
        };
        let act = Act::new(&input.by, &input.reason, "pause")?;
        change(host, &p.id, &input.key, Some(&before), Some(&rule), &act)?;
        view(host, &p.id, &input.key, now)
    }
}

/// A rule named with a reason.
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
#[serde(default)]
pub struct RemoveInput {
    /// Project id.
    pub project: String,
    /// The rule's key.
    pub key: String,
    /// Why.
    pub reason: String,
    /// Who (set by the adapter).
    pub by: String,
}

/// `rules.remove`: remove a rule; its history stays, and restores it.
pub struct Remove;

impl Command for Remove {
    const NAME: &'static str = "rules.remove";
    const ACCESS: Access = Access::Write;
    type Input = RemoveInput;
    type Output = ();

    async fn run<H: Host>(host: &H, _: &Caller, input: RemoveInput) -> Result<(), Error> {
        let p = host.project(&input.project).await.ok_or(Error::NotFound)?;
        let all = host.meta().alert_rules(&p.id).map_err(store)?;
        // One that cannot be read too: the history keeps what was stored.
        let before = all
            .into_iter()
            .find(|r| r.key == input.key)
            .map(|r| (Rule::parse(&r.json).unwrap_or_default(), r.json))
            .ok_or_else(|| unknown(&input.key))?;
        let act = Act::new(&input.by, &input.reason, "remove")?;
        change(host, &p.id, &input.key, Some(&before), None, &act)
    }
}

/// The input of `rules.history`.
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
#[serde(default)]
pub struct HistoryInput {
    /// Project id.
    pub project: String,
    /// One rule's key; none: every rule, removed ones included.
    pub key: Option<String>,
}

/// The fields that differ between two stored rules.
fn moved(before: Option<&str>, after: Option<&str>) -> Vec<Moved> {
    let read = |j: Option<&str>| -> Option<Map<String, Value>> { serde_json::from_str(j?).ok() };
    let (Some(b), Some(a)) = (read(before), read(after)) else {
        return Vec::new();
    };
    a.iter()
        .filter(|(k, v)| b.get(*k) != Some(*v))
        .map(|(k, v)| Moved {
            field: k.clone(),
            before: b.get(k).cloned().unwrap_or(Value::Null),
            after: v.clone(),
        })
        .collect()
}

fn change_view(c: AlertRuleChange) -> ChangeView {
    let words = |j: Option<&str>| j.and_then(Rule::parse).map(|r| r.words());
    ChangeView {
        before: words(c.before.as_deref()),
        after: words(c.after.as_deref()),
        moved: moved(c.before.as_deref(), c.after.as_deref()),
        id: c.id,
        key: c.key,
        at: c.at,
        by: c.author,
        action: c.action,
        reason: c.reason,
    }
}

/// The last changes of `key`, or of every rule, newest first.
///
/// # Errors
/// The store.
pub fn history<H: Host>(
    host: &H,
    project: &str,
    key: Option<&str>,
) -> Result<Vec<ChangeView>, Error> {
    Ok(host
        .meta()
        .alert_rule_changes(project, key, MAX_HISTORY)
        .map_err(store)?
        .into_iter()
        .map(change_view)
        .collect())
}

/// `rules.history`: who changed what, when, why, and the value before.
pub struct GetHistory;

impl Command for GetHistory {
    const NAME: &'static str = "rules.history";
    const ACCESS: Access = Access::Read;
    type Input = HistoryInput;
    type Output = Vec<ChangeView>;

    async fn run<H: Host>(
        host: &H,
        _: &Caller,
        input: HistoryInput,
    ) -> Result<Vec<ChangeView>, Error> {
        let p = host.project(&input.project).await.ok_or(Error::NotFound)?;
        history(host, &p.id, input.key.as_deref())
    }
}

/// The input of `rules.restore`.
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
#[serde(default)]
pub struct RestoreInput {
    /// Project id.
    pub project: String,
    /// The rule's key.
    pub key: String,
    /// The change to undo, by its id in the history; none: the last one.
    pub change: Option<i64>,
    /// Why; empty: `undo`.
    pub reason: String,
    /// Who (set by the adapter).
    pub by: String,
}

/// `rules.restore`: bring back what a rule was before a change. Undoing a
/// creation removes the rule, undoing a removal brings it back.
pub struct Restore;

impl Command for Restore {
    const NAME: &'static str = "rules.restore";
    const ACCESS: Access = Access::Write;
    type Input = RestoreInput;
    type Output = Option<RuleView>;

    async fn run<H: Host>(
        host: &H,
        _: &Caller,
        input: RestoreInput,
    ) -> Result<Option<RuleView>, Error> {
        let p = host.project(&input.project).await.ok_or(Error::NotFound)?;
        let now = chrono::Utc::now().timestamp();
        let changes = host
            .meta()
            .alert_rule_changes(&p.id, Some(&input.key), MAX_HISTORY)
            .map_err(store)?;
        let undone = match input.change {
            Some(id) => changes.into_iter().find(|c| c.id == id),
            None => changes.into_iter().next(),
        }
        .ok_or_else(|| Error::Invalid("no such change of this rule".into()))?;
        let before = stored(host, &p.id, &input.key)?;
        let back = undone
            .before
            .as_deref()
            .map(|j| {
                Rule::parse(j)
                    .ok_or_else(|| Error::Storage("the value before cannot be read".into()))
            })
            .transpose()?;
        if before.as_ref().map(|(r, _)| r) == back.as_ref() {
            return Err(Error::Invalid("the rule already is what it was".into()));
        }
        let reason = if input.reason.trim().is_empty() {
            "undo"
        } else {
            input.reason.as_str()
        };
        let act = Act::new(&input.by, reason, "restore")?;
        change(
            host,
            &p.id,
            &input.key,
            before.as_ref(),
            back.as_ref(),
            &act,
        )?;
        if back.is_none() {
            return Ok(None);
        }
        view(host, &p.id, &input.key, now).map(Some)
    }
}

/// The zone asked, else the caller's, else UTC.
fn zone(c: &Caller, asked: Option<&str>) -> Result<chrono_tz::Tz, Error> {
    match asked.map(str::trim).filter(|t| !t.is_empty()) {
        Some(t) => t
            .parse()
            .map_err(|_| Error::Invalid("tz: an IANA time zone, as in Europe/Paris".into())),
        None => Ok(c
            .tz
            .as_deref()
            .and_then(|t| t.parse().ok())
            .unwrap_or(chrono_tz::UTC)),
    }
}

/// The input of `rules.drafts`.
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
#[serde(default)]
pub struct DraftsInput {
    /// Project id.
    pub project: String,
    /// Dismissed drafts too.
    pub dismissed: bool,
    /// Time zone of the hours proposed and of the dates; the caller's
    /// without it.
    pub tz: Option<String>,
}

/// `rules.drafts` (#1141, D-202): the drafts stored, then the rules the
/// app's own history suggests, each with its numbers and how often it
/// would have fired. It stores and sends nothing.
pub struct GetDrafts;

impl Command for GetDrafts {
    const NAME: &'static str = "rules.drafts";
    const ACCESS: Access = Access::Read;
    type Input = DraftsInput;
    type Output = Drafts;

    async fn run<H: Host>(host: &H, c: &Caller, input: DraftsInput) -> Result<Drafts, Error> {
        let p = host.project(&input.project).await.ok_or(Error::NotFound)?;
        let tz = zone(c, input.tz.as_deref())?;
        let now = chrono::Utc::now();
        let started = std::time::Instant::now();
        let all = list(host, &p.id, now.timestamp())?;
        let mut out = Box::pin(propose(host, &p, None, tz, now)).await;
        // A key that is taken was decided on, or is shown from the store.
        out.drafts.retain(|d| all.iter().all(|r| r.key != d.key));
        let mut kept = Vec::new();
        for r in all {
            let wanted =
                r.state == State::Draft || (input.dismissed && r.state == State::Dismissed);
            if !wanted {
                continue;
            }
            let late = started.elapsed() > 2 * crate::rules::drafts::MAX_TIME;
            let replay = if late {
                out.complete = false;
                Replay {
                    note: Some("Not replayed: out of time, ask for this one alone".into()),
                    ..Replay::default()
                }
            } else {
                Box::pin(replay(host, &p, &r.rule, tz, now)).await
            };
            kept.push(Draft {
                key: r.key,
                words: r.words,
                rule: r.rule,
                evidence: r.reason,
                replay,
                stored: true,
            });
        }
        kept.append(&mut out.drafts);
        out.drafts = kept;
        Ok(out)
    }
}

/// The input of `rules.replay`.
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
#[serde(default)]
pub struct ReplayInput {
    /// Project id.
    pub project: String,
    /// A stored rule or a proposed draft to start from; none: a new rule.
    pub key: Option<String>,
    /// The fields to try over it, as `rules.set` takes them.
    pub fields: Map<String, Value>,
    /// Time zone of the dates; the caller's without it.
    pub tz: Option<String>,
}

/// What `rules.replay` answers.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct Replayed {
    /// The rule replayed, in plain words.
    pub words: String,
    /// Its fields.
    pub rule: Rule,
    /// The same as a sentence.
    pub text: String,
    /// How often it would have fired.
    pub replay: Replay,
}

/// `rules.replay` (#1141, D-202): how often a rule, with the values tried,
/// would have fired over the last four weeks. It stores and sends nothing.
pub struct GetReplay;

impl Command for GetReplay {
    const NAME: &'static str = "rules.replay";
    const ACCESS: Access = Access::Read;
    type Input = ReplayInput;
    type Output = Replayed;

    async fn run<H: Host>(host: &H, c: &Caller, input: ReplayInput) -> Result<Replayed, Error> {
        let p = host.project(&input.project).await.ok_or(Error::NotFound)?;
        let tz = zone(c, input.tz.as_deref())?;
        let now = chrono::Utc::now();
        let base = match input.key.as_deref().filter(|k| !k.is_empty()) {
            None => Rule::default(),
            Some(key) => match stored(host, &p.id, key)? {
                Some((r, _)) => r,
                None => Box::pin(propose(host, &p, Some(key), tz, now))
                    .await
                    .drafts
                    .into_iter()
                    .next()
                    .map(|d| d.rule)
                    .ok_or_else(|| unknown(key))?,
            },
        };
        // Its state changes nothing to the replay, and a draft may miss
        // its value.
        let mut rule = overlay(&base, &input.fields)?;
        rule.state = State::Draft;
        rule.paused_until = None;
        rule.validate().map_err(Error::Invalid)?;
        let replay = Box::pin(replay(host, &p, &rule, tz, now)).await;
        Ok(Replayed {
            words: rule.words(),
            text: replay.words(),
            rule,
            replay,
        })
    }
}

/// `rules.dismiss` (#1141, D-202): refuse a draft, stored or proposed. It
/// is not proposed again until someone asks for the dismissed ones.
pub struct Dismiss;

impl Command for Dismiss {
    const NAME: &'static str = "rules.dismiss";
    const ACCESS: Access = Access::Write;
    type Input = RemoveInput;
    type Output = RuleView;

    async fn run<H: Host>(host: &H, c: &Caller, input: RemoveInput) -> Result<RuleView, Error> {
        let p = host.project(&input.project).await.ok_or(Error::NotFound)?;
        let act = Act::new(&input.by, &input.reason, "dismiss")?;
        let now = chrono::Utc::now();
        let key = input.key.as_str();
        let before = stored(host, &p.id, key)?;
        let rule = match &before {
            Some((r, _)) if r.state == State::Draft => r.clone(),
            Some(_) => return Err(Error::Invalid("only a draft is dismissed".into())),
            None => {
                let tz = zone(c, None)?;
                Box::pin(propose(host, &p, Some(key), tz, now))
                    .await
                    .drafts
                    .into_iter()
                    .next()
                    .map(|d| d.rule)
                    .ok_or_else(|| unknown(key))?
            }
        };
        let rule = Rule {
            state: State::Dismissed,
            ..rule
        };
        change(host, &p.id, key, before.as_ref(), Some(&rule), &act)?;
        view(host, &p.id, key, now.timestamp())
    }
}
