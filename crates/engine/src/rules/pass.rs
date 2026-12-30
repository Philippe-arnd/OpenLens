//! The pass that runs the active rules (#1139), every five minutes; a
//! rule over a day or more is run every hour. Each rule is judged on the
//! figures [`super::read`] read for all of them, then opens, keeps or
//! closes its incident `rule:<key>` through the same path as every other
//! alert: quiet hours, planned maintenance and channels apply. It is
//! announced once, and once more when it ends.
//!
//! What was not measured is never read as a problem: a failed read, a
//! sample under the rule's minimum and a time when nothing could arrive
//! change nothing.

use std::collections::HashMap;

use chrono::{DateTime, Duration, Utc};
use openlens_meta::{Meta, Project};
use openlens_query::QueryEngine;
use serde::{Deserialize, Serialize};

use super::hours::Hours;
use super::read::{self, Ask, Got, Slot};
use super::words::{duration, number};
use super::{Against, Condition, Measure, Rule, State, Subject, incident};
use crate::commands::Host;
use crate::commands::alerts::{Seen, notify, track_at};

/// The setting that says when rules last ran and when a gap last ended.
const HEARD: &str = "alert_rules_pass";
/// A pass this late means OpenLens was stopped: nothing could arrive.
const GAP_SECS: i64 = 900;
/// New errors one rule tells one by one in a pass, those most people met;
/// one more message counts the others. A protection of the channels.
const MAX_TOLD: usize = 5;

/// What a check of a rule said.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Outcome {
    /// The condition does not hold.
    #[default]
    Ok,
    /// The condition holds.
    Firing,
    /// The sample is under the rule's minimum: no verdict.
    SmallSample,
    /// Nothing to measure in the window.
    NoData,
    /// Outside the rule's hours, or too soon after they start.
    OutsideHours,
    /// The figures could not be read: no verdict.
    NotRead,
    /// OpenLens could not hear the app during the window: no verdict.
    NotHeard,
}

/// The last check of a rule.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Check {
    /// When (Unix seconds).
    pub at: i64,
    /// What it said.
    pub outcome: Outcome,
    /// The figure measured.
    pub value: Option<f64>,
    /// The figure it was compared with.
    pub base: Option<f64>,
    /// The sample of the figure.
    pub sample: i64,
    /// The change it was judged on, in percent, for a rule that compares.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub change: Option<f64>,
    /// The time watched since the last thing counted, in seconds, for a rule
    /// on silence that does not fire.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub silence: Option<i64>,
    /// The same, in words.
    pub text: String,
    /// The feature it watches, or its success event, left the map.
    #[serde(skip)]
    pub gone: bool,
}

/// The windows a rule reads at `now`: the one it judges, and the one it
/// compares with. None when its hours hold no such window.
pub(crate) fn slots(rule: &Rule, now: DateTime<Utc>) -> Option<(Slot, Option<Slot>)> {
    let secs = i64::from(rule.window_minutes) * 60;
    let h = Hours::of(rule);
    // What did not happen, and what is new, is counted over the time
    // watched: the night does not count, and is not lost either.
    if rule.condition == Condition::Nothing || rule.measure == Measure::NewError {
        let from = h.since(now, secs)?;
        return Some((Slot { from, to: now }, None));
    }
    let from = now - Duration::seconds(secs);
    let slot = Slot { from, to: now };
    let base = rule.condition.compares().then(|| match rule.against {
        Against::Previous => Slot {
            from: from - Duration::seconds(secs),
            to: from,
        },
        Against::Day | Against::Week => {
            let days = if rule.against == Against::Day { 1 } else { 7 };
            let to = h.days_before(now, days);
            Slot {
                from: to - Duration::seconds(secs),
                to,
            }
        }
    });
    Some((slot, base))
}

/// Whether the rule may open an incident at `now`: inside its hours, and,
/// for a window shorter than a day, once they have lasted a full window.
pub(crate) fn watching(rule: &Rule, now: DateTime<Utc>) -> bool {
    let h = Hours::of(rule);
    if h.always() {
        return true;
    }
    let Some((start, _)) = h.open_at(now) else {
        return false;
    };
    rule.condition == Condition::Nothing
        || rule.measure == Measure::NewError
        || rule.measure.at_once()
        || rule.window_minutes >= 1440
        || now - Duration::minutes(i64::from(rule.window_minutes)) >= start
}

/// What the figures say of the rule, whatever its hours.
pub(crate) fn judge(rule: &Rule, got: &Got, base: Option<&Got>) -> Check {
    let subject = rule.subject.as_deref();
    // Only a level is compared with the rule's value itself.
    let level = matches!(rule.condition, Condition::Above | Condition::Below);
    let show = |v: f64| rule.measure.read(v, rule.value.filter(|_| level), subject);
    // With anonymous users, a number of people is an average (D-322). It is
    // shown, and compared with a level, as whole people; a change is made
    // before that. Without them it is whole already.
    let whole = |v: f64| {
        if read::of_people(rule.measure) {
            crate::population::whole(v) as f64
        } else {
            v
        }
    };
    let min = i64::from(rule.min_sample);
    let mut c = Check {
        value: got.value.map(whole),
        base: base.and_then(|b| b.value).map(whole),
        sample: got.sample,
        ..Check::default()
    };
    let unit = rule.measure.sample().unwrap_or("in the period compared");
    // The sample of a count compared over time is the count before.
    let sample = match (base, rule.measure.sample()) {
        (Some(b), None) => b.sample,
        (Some(b), Some(_)) => b.sample.min(got.sample),
        (None, _) => got.sample,
    };
    if rule.measure.sample().is_some() && got.sample == 0 {
        c.gone = rule.measure.by_feature() && got.note.is_some();
        c.outcome = Outcome::NoData;
        c.text = got
            .note
            .clone()
            .unwrap_or_else(|| "nothing to measure in the window".into());
        return c;
    }
    if min > 0 && sample < min {
        c.outcome = Outcome::SmallSample;
        c.text = format!("sample too small: {sample} {unit}, the rule asks for {min}");
        return c;
    }
    let Some(exact) = got.value else {
        c.outcome = Outcome::NoData;
        c.text = got
            .note
            .clone()
            .unwrap_or_else(|| "nothing to measure in the window".into());
        return c;
    };
    let v = whole(exact);
    let limit = rule.value.unwrap_or(f64::NAN);
    let of = got
        .note
        .as_deref()
        .map(|n| format!(" on {n}"))
        .unwrap_or_default();
    let from = rule
        .measure
        .sample()
        .map(|u| format!(", of {} {u}", got.sample))
        .unwrap_or_default();
    let fires = match rule.condition {
        Condition::Above => {
            c.text = format!("{}{of}{from}", show(v));
            v > limit
        }
        Condition::Below => {
            c.text = format!("{}{of}{from}", show(v));
            v < limit
        }
        Condition::Nothing => {
            c.text = if v > 0.0 {
                format!("{} in the window", number(v))
            } else {
                "none in the window".into()
            };
            v <= 0.0
        }
        Condition::Rises | Condition::Falls => {
            let before = base.and_then(|b| b.value).unwrap_or(0.0);
            if before <= 0.0 {
                c.outcome = Outcome::NoData;
                c.text = format!("{} now, nothing before to compare with", show(v));
                return c;
            }
            let change = (exact - before) * 100.0 / before;
            c.change = Some(change);
            c.text = format!(
                "{} now, {} before ({change:+.0}%){from}",
                show(v),
                show(whole(before))
            );
            if rule.condition == Condition::Rises {
                change > limit
            } else {
                -change > limit
            }
        }
    };
    c.outcome = if fires { Outcome::Firing } else { Outcome::Ok };
    c
}

/// What a check says of the rule's incident: it holds, it is over, or
/// nothing (`None`: the incident stays as it is). With no request, session
/// or period to compare with, a problem seen before is not over: an app
/// that is fully down also has none. A subject that is gone (its success
/// event, the availability target, the job, the feature) ends it.
pub(crate) fn holds(rule: &Rule, c: &Check) -> Option<bool> {
    match c.outcome {
        Outcome::Firing => Some(true),
        Outcome::Ok => Some(false),
        Outcome::NoData if c.gone => Some(false),
        // A job rule reads what OpenLens keeps: with no job left to judge,
        // its subject is gone.
        Outcome::NoData
            if (rule.measure.sample().is_some() && !rule.measure.at_once())
                || c.value.is_some() =>
        {
            None
        }
        Outcome::NoData => Some(false),
        _ => None,
    }
}

/// Whether the people the app could not reach have to be looked for in
/// `got`: who never reached the server had a network problem, not the
/// app's (D-157). They are left out before the rule is said to fire, and
/// of both periods compared.
pub(crate) fn asks_reach(rule: &Rule, got: &Got) -> bool {
    rule.measure == Measure::FailedRequests
        && (rule.condition.compares() || judge(rule, got, None).outcome == Outcome::Firing)
}

/// `got` without the people `slot` could not reach; as it was when that
/// is not known. They are taken off the number they are in: with anonymous
/// users, the average of the days, or the fuller of two days
/// ([`Slot::cut`]).
pub(crate) async fn reached(q: &QueryEngine, project: &str, slot: Slot, got: &mut Got) {
    let daily = q.daily(project).await.unwrap_or_default();
    let Some(days) = slot.cut(daily) else {
        let n = away(q, project, slot).await;
        let n = slot.ago(Utc::now()).average(daily.of_all(), n);
        got.value = got.value.map(|v| (v - n).max(0.0));
        return;
    };
    let asks = days.map(|slot| Ask {
        measure: Measure::FailedRequests,
        subject: None,
        slot,
        floor: 0,
        lowest: false,
    });
    let read = read::figures(q, project, None, Measure::FailedRequests, &asks);
    let Ok(all) = Box::pin(read).await else {
        return;
    };
    let mut left: f64 = 0.0;
    for (day, all) in days.into_iter().zip(all) {
        let n = away(q, project, day).await;
        left = left.max(all.value.unwrap_or(0.0) - n as f64);
    }
    got.value = got.value.map(|_| left);
}

/// The people `slot` could not reach; none when that is not known.
async fn away(q: &QueryEngine, project: &str, slot: Slot) -> i64 {
    crate::reach::read::unreached_users(q, project, slot.from, slot.to)
        .await
        .unwrap_or(0)
}

/// How long before the window of `rule` its people are counted from, in
/// seconds ([`Slot::cut`]).
async fn counted_before(q: &QueryEngine, project: &str, rule: &Rule, now: DateTime<Utc>) -> i64 {
    if !read::of_people(rule.measure) {
        return 0;
    }
    let daily = q.daily(project).await.unwrap_or_default();
    slots(rule, now)
        .and_then(|(slot, _)| {
            let [before, _] = slot.cut(daily)?;
            Some((slot.from - before.from).num_seconds())
        })
        .unwrap_or(0)
}

/// Whether the rule fires on something missing: then a time when nothing
/// could arrive must not be read as silence.
fn fires_on_absence(rule: &Rule) -> bool {
    rule.measure.counts()
        && matches!(
            rule.condition,
            Condition::Nothing | Condition::Below | Condition::Falls
        )
}

/// Whether OpenLens could hear the app long enough, at `now`, for the
/// rule to say that something is missing: its window, a day at most,
/// since `deaf` (when it last could not hear). The figures of a route are
/// read late, so they are heard later too. A silence is counted in watched
/// time: a rule with hours must have heard the app over all of it.
pub(crate) fn heard(rule: &Rule, now: i64, deaf: Option<i64>) -> bool {
    let late = if rule.measure == Measure::RouteRequests {
        read::STATS_LATE
    } else {
        0
    };
    let window = i64::from(rule.window_minutes.min(1440)) * 60;
    let Some(deaf) = deaf.filter(|_| fires_on_absence(rule)) else {
        return true;
    };
    let h = Hours::of(rule);
    if rule.condition == Condition::Nothing && !h.always() {
        return DateTime::from_timestamp(now, 0)
            .and_then(|t| h.since(t, window))
            .is_some_and(|from| deaf + late <= from.timestamp());
    }
    now - deaf >= window + late
}

/// When OpenLens last could not hear the app: the server without a
/// network (`offline`), or OpenLens itself stopped, seen by a pass that
/// comes late.
fn deaf_since(meta: &Meta, project: &str, now: i64, offline: Option<i64>) -> Option<i64> {
    let stored = meta.project_setting(project, HEARD).ok().flatten();
    let (last, mut gap) = stored
        .as_deref()
        .and_then(|s| s.split_once(' '))
        .and_then(|(a, b)| Some((a.parse::<i64>().ok()?, b.parse::<i64>().ok()?)))
        .unwrap_or((now, 0));
    if now - last > GAP_SECS {
        gap = now;
    }
    let _ = meta.set_project_setting(project, HEARD, &format!("{now} {gap}"));
    offline.into_iter().chain((gap > 0).then_some(gap)).max()
}

/// Whether the rule is due: a window of a day or more every hour, the
/// others at each pass.
fn due(rule: &Rule, hourly: bool) -> bool {
    hourly || rule.window_minutes < 1440
}

/// Run the project's active rules at `now`. `hourly` also runs those over
/// a day or more. `offline` is when the server itself last had no network
/// (Unix seconds).
pub async fn run<H: Host>(
    host: &H,
    p: &Project,
    now: DateTime<Utc>,
    offline: Option<i64>,
    hourly: bool,
) {
    let meta = host.meta();
    let at = now.timestamp();
    let rules: Vec<(String, Rule)> = meta
        .alert_rules(&p.id)
        .unwrap_or_default()
        .into_iter()
        .filter_map(|r| Some((r.key, Rule::parse(&r.json)?)))
        .filter(|(_, r)| r.state_at(at) == State::Active)
        .collect();
    // Noted even with no rule, so that the first one is not told that
    // OpenLens was away.
    let deaf = deaf_since(meta, &p.id, at, offline);
    if rules.is_empty() {
        return;
    }
    let open: Vec<String> = meta
        .incidents_by_rule(&p.id, super::PREFIX)
        .unwrap_or_default()
        .into_iter()
        .filter(|(_, _, open)| *open)
        .map(|(r, _, _)| r)
        .collect();
    let mut checks: Vec<(String, Check)> = Vec::new();
    // Outside its hours a rule opens nothing: it is read only to close
    // the incident it left open.
    let mut read_now: Vec<(&str, &Rule, bool)> = Vec::new();
    for (key, r) in rules.iter().filter(|(_, r)| due(r, hourly)) {
        let on = watching(r, now);
        if on || open.contains(&incident(key)) {
            read_now.push((key.as_str(), r, on));
        } else {
            checks.push((
                key.clone(),
                Check {
                    at,
                    outcome: Outcome::OutsideHours,
                    text: "outside its hours".into(),
                    ..Check::default()
                },
            ));
        }
    }
    let figures = Box::pin(read_all(host, p, &read_now, now)).await;
    let errors = Box::pin(new_errors(host, p, &read_now, now)).await;
    for (key, r, on) in &read_now {
        let mut c = match r.measure {
            Measure::NewError => match &errors {
                Some(list) => Box::pin(announce_new(host, p, key, r, list, now)).await,
                None => not_read(),
            },
            Measure::ErrorBudget => budget(meta, &p.id, r, now),
            Measure::JobGap | Measure::JobTime => super::jobs::check(meta, &p.id, r, now),
            _ => match figures.get(*key) {
                Some((got, _)) if got.unread => Check {
                    text: "too many routes or hosts to read at once: name one".into(),
                    ..not_read()
                },
                Some((got, base)) => {
                    let mut c = judge(r, got, base.as_ref());
                    if r.condition == Condition::Nothing && c.outcome == Outcome::Ok {
                        let last = match r.measure {
                            Measure::RouteRequests => {
                                Box::pin(super::gauge::last_request(host.query(), &p.id, r, now))
                                    .await
                            }
                            _ => got.last,
                        };
                        c.silence = last.and_then(|t| super::gauge::silence(r, t, now));
                    }
                    c
                }
                None => not_read(),
            },
        };
        c.at = at;
        if c.outcome == Outcome::Firing
            && !heard(
                r,
                at - counted_before(host.query(), &p.id, r, now).await,
                deaf,
            )
        {
            c.outcome = Outcome::NotHeard;
            c.text = "OpenLens could not hear the app for a part of the window".into();
        }
        if r.measure != Measure::NewError {
            settle(host, p, key, r, *on, &c, at).await;
        }
        if !on && c.outcome == Outcome::Firing {
            c.outcome = Outcome::OutsideHours;
        }
        checks.push(((*key).to_owned(), c));
    }
    let stored: Vec<(String, String)> = checks
        .into_iter()
        .filter_map(|(k, c)| Some((k, serde_json::to_string(&c).ok()?)))
        .collect();
    let _ = meta.record_rule_checks(&p.id, &stored);
}

pub(crate) fn not_read() -> Check {
    Check {
        outcome: Outcome::NotRead,
        text: "the figures could not be read".into(),
        ..Check::default()
    }
}

/// Whether the project has a feature map, or may have one: for a caller
/// that was given none.
pub(super) fn has_map(meta: &Meta, project: &str) -> bool {
    !matches!(meta.feature_map(project), Ok(None))
}

/// The figures of the rules, by key: one read per measure. A measure that
/// could not be read is absent.
async fn read_all<H: Host>(
    host: &H,
    p: &Project,
    rules: &[(&str, &Rule, bool)],
    now: DateTime<Utc>,
) -> HashMap<String, (Got, Option<Got>)> {
    let mut out = HashMap::new();
    let by_feature = rules
        .iter()
        .any(|(_, r, _)| r.measure.subject() == Subject::Feature);
    let map = if by_feature {
        host.feature_map(&p.id).await.map(|(m, _)| m)
    } else {
        None
    };
    // A map that could not be read is not a map without the feature: that
    // would end the incident, and announce it again at the next pass.
    let unread = by_feature && map.is_none() && has_map(host.meta(), &p.id);
    for &m in super::MEASURES {
        if m == Measure::NewError || m.at_once() {
            continue;
        }
        if unread && m.subject() == Subject::Feature {
            continue;
        }
        // Each rule's asks, with where they start in the list.
        let mut asks: Vec<Ask> = Vec::new();
        let mut of: Vec<(&str, &Rule, usize, bool)> = Vec::new();
        for (key, r, _) in rules.iter().filter(|(_, r, _)| r.measure == m) {
            let Some((slot, base)) = slots(r, now) else {
                continue;
            };
            let ask = |slot: Slot| Ask {
                measure: m,
                subject: r.subject.clone(),
                slot,
                floor: i64::from(r.min_sample),
                lowest: r.condition == Condition::Below,
            };
            of.push((*key, *r, asks.len(), base.is_some()));
            asks.push(ask(slot));
            asks.extend(base.map(ask));
        }
        if asks.is_empty() {
            continue;
        }
        let Ok(got) = read::figures(host.query(), &p.id, map.as_ref(), m, &asks).await else {
            continue;
        };
        for (key, r, i, compared) in of {
            let Some(mut first) = got.get(i).cloned() else {
                continue;
            };
            let mut base = if compared {
                got.get(i + 1).cloned()
            } else {
                None
            };
            if asks_reach(r, &first) {
                for (got, ask) in [(Some(&mut first), i), (base.as_mut(), i + 1)] {
                    let (Some(got), Some(a)) = (got, asks.get(ask)) else {
                        continue;
                    };
                    reached(host.query(), &p.id, a.slot, got).await;
                }
            }
            out.insert(key.to_owned(), (first, base));
        }
    }
    out
}

/// The error budget of production: the days left at the last day's rate.
/// Once it is spent there are none to announce: the rule holds while it
/// still goes down, and says that the budget is spent.
pub(crate) fn budget(meta: &Meta, project: &str, rule: &Rule, now: DateTime<Utc>) -> Check {
    let target = match crate::slo::read_target(meta, project, crate::maintenance::PRODUCTION) {
        Ok(Some(target)) => target,
        Ok(None) => {
            return Check {
                outcome: Outcome::NoData,
                text: "production has no availability target".into(),
                ..Check::default()
            };
        }
        Err(_) => {
            return Check {
                text: "the availability targets cannot be read".into(),
                ..not_read()
            };
        }
    };
    let Ok(slo) = crate::slo::slo(meta, project, crate::maintenance::PRODUCTION, target, now)
    else {
        return not_read();
    };
    if slo.spent() {
        let down = slo.down_per_day() > 0.0;
        let fires = down && rule.value.is_some_and(|v| v > 0.0);
        return Check {
            outcome: if fires { Outcome::Firing } else { Outcome::Ok },
            text: if down {
                "the budget is already spent".into()
            } else {
                "the budget is already spent, no down time in the last day".into()
            },
            ..Check::default()
        };
    }
    let Some(days) = slo.days_left() else {
        return Check {
            outcome: Outcome::Ok,
            text: "no down time in the last day".into(),
            ..Check::default()
        };
    };
    let got = Got {
        value: Some(days),
        ..Got::default()
    };
    judge(rule, &got, None)
}

/// Open, keep or close the rule's incident as its check says.
async fn settle<H: Host>(
    host: &H,
    p: &Project,
    key: &str,
    rule: &Rule,
    on: bool,
    c: &Check,
    at: i64,
) {
    let failing = match holds(rule, c) {
        Some(true) if on => true,
        Some(false) => false,
        _ => return,
    };
    let name = incident(key);
    // The incident keeps the words of the rule as it was then.
    let cause = format!("{} ({})", rule.words(), c.text);
    let seen = Seen {
        rule: &name,
        failing,
        cause: &cause,
        wait: i64::from(rule.wait_minutes) * 60,
    };
    let was_open = host
        .meta()
        .open_incident(&p.id, &name)
        .ok()
        .flatten()
        .is_some();
    Box::pin(track_at(host, &p.id, &p.name, &seen, at)).await;
    // With no wait, the pass that opens it announces it.
    if failing && !was_open && rule.wait_minutes == 0 {
        Box::pin(track_at(host, &p.id, &p.name, &seen, at)).await;
    }
}

/// The error groups the rules on new errors need, read once.
async fn new_errors<H: Host>(
    host: &H,
    p: &Project,
    rules: &[(&str, &Rule, bool)],
    now: DateTime<Utc>,
) -> Option<Vec<read::NewError>> {
    let from = rules
        .iter()
        .filter(|(_, r, _)| r.measure == Measure::NewError)
        .filter_map(|(_, r, _)| slots(r, now))
        .map(|(s, _)| s.from)
        .min()?;
    read::new_errors(host.query(), &p.id, from, now).await.ok()
}

/// Announce, once each, the error groups first seen in the rule's window
/// and met by more people than it says: [`MAX_TOLD`] one by one, the others
/// counted together.
async fn announce_new<H: Host>(
    host: &H,
    p: &Project,
    key: &str,
    rule: &Rule,
    list: &[read::NewError],
    now: DateTime<Utc>,
) -> Check {
    let Some((slot, _)) = slots(rule, now) else {
        return not_read();
    };
    let limit = rule.value.unwrap_or(f64::NAN);
    let meta = host.meta();
    let at = now.timestamp();
    let base = incident(key);
    // Unread, every error would look new, and be announced again.
    let Ok(announced) = meta.incidents_by_rule(&p.id, &format!("{base}:")) else {
        return not_read();
    };
    let known: HashMap<String, i64> = announced
        .into_iter()
        .map(|(r, started, _)| (r, started))
        .collect();
    let mut fresh: Vec<&read::NewError> = list
        .iter()
        .filter(|e| e.first >= slot.from.timestamp())
        .collect();
    // The one most people met, over the limit or not.
    let most = fresh.iter().map(|e| e.users).max().unwrap_or(0);
    fresh.retain(|e| e.users as f64 > limit);
    let mut told = 0;
    let mut others: Vec<String> = Vec::new();
    for e in &fresh {
        let name = format!("{base}:{}", crate::commands::short_hash(&e.fingerprint));
        if known
            .get(&name)
            .is_some_and(|t| at - t < read::NEW_DAYS * 86_400)
        {
            continue;
        }
        let cause = format!("{} — {} people", e.sample, e.users);
        if let Ok(id) = meta.start_incident(&p.id, &name, at, &cause) {
            let _ = meta.incident_notified(id, at);
            let _ = meta.end_incident(id, at);
            if told == MAX_TOLD {
                others.push(name);
                continue;
            }
            told += 1;
            Box::pin(notify(
                host,
                &p.id,
                &format!("🟠 {}: a new error", p.name),
                &format!("{cause}\nSee Errors in OpenLens."),
                &name,
                false,
            ))
            .await;
        }
    }
    if let Some(name) = others.first() {
        let n = others.len();
        let s = if n == 1 { "" } else { "s" };
        Box::pin(notify(
            host,
            &p.id,
            &format!("🟠 {}: and {n} more new error{s}", p.name),
            "See Errors in OpenLens.",
            name,
            false,
        ))
        .await;
    }
    Check {
        outcome: if fresh.is_empty() {
            Outcome::Ok
        } else {
            Outcome::Firing
        },
        value: Some(most as f64),
        text: match fresh.len() {
            0 => format!("no new error in the last {}", duration(rule.window_minutes)),
            1 => "1 new error".into(),
            n => format!("{n} new errors"),
        },
        ..Check::default()
    }
}

/// The words of the rule behind an incident, for its messages.
#[must_use]
pub fn title(meta: &Meta, project: &str, incident: &str) -> Option<String> {
    stored(meta, project, incident).map(|r| r.words())
}

/// The feature the rule behind an incident watches, by key.
pub(crate) fn feature(meta: &Meta, project: &str, incident: &str) -> Option<String> {
    stored(meta, project, incident)
        .filter(|r| r.measure.subject() == Subject::Feature)
        .and_then(|r| r.subject)
}

/// Whether the rule behind an incident is urgent: quiet hours do not hold
/// it.
#[must_use]
pub fn urgent(meta: &Meta, project: &str, incident: &str) -> bool {
    stored(meta, project, incident).is_some_and(|r| r.urgent)
}

/// What the rule behind an incident measures; none for another alert, or a
/// removed rule.
pub(crate) fn measure(meta: &Meta, project: &str, incident: &str) -> Option<Measure> {
    stored(meta, project, incident).map(|r| r.measure)
}

fn stored(meta: &Meta, project: &str, incident: &str) -> Option<Rule> {
    let key = super::key_of(incident)?;
    meta.alert_rules(project)
        .ok()?
        .into_iter()
        .find(|r| r.key == key)
        .and_then(|r| Rule::parse(&r.json))
}
