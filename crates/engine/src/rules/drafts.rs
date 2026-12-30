//! Rules proposed from the app's own history (#1141, D-202). Each draft
//! says the numbers behind it and how often it would have fired. Its
//! value is the edge of what the history holds, never a general
//! threshold; with too little history it is left empty, to choose with
//! the owner.
//!
//! Nothing is stored here: a draft is computed when it is asked for, and
//! becomes a rule only when someone sets it.

use std::collections::BTreeMap;
use std::time::{Duration as Clock, Instant};

use chrono::{DateTime, Datelike, Duration, NaiveDate, Timelike, Utc};
use openlens_featuremap::{Feature, FeatureMap};
use openlens_meta::{MetaError, Project};
use serde::Serialize;

use super::hours::{DAYS as WEEK, Hours};
use super::pass::{budget, has_map};
use super::replay::{self, History, Replay};
use super::words::{days, duration, number};
use super::{Condition, Measure, Rule, State, read};
use crate::commands::Host;

/// Days of history a value needs: every weekday seen twice.
pub const MIN_DAYS: i64 = 14;
/// Key actions of the map proposed at most.
const MAX_ROUTES: usize = 5;
/// External hosts proposed at most, the most called.
const MAX_HOSTS: usize = 3;
/// Success events proposed at most, in the map's order.
const MAX_SUCCESSES: usize = 3;
/// Targets of the map that get a rule at most.
const MAX_TARGETS: usize = 20;
/// Time after which no other draft is computed.
pub const MAX_TIME: Clock = Clock::from_secs(20);

/// A rule proposed.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct Draft {
    /// The key it would have.
    pub key: String,
    /// The rule in plain words.
    pub words: String,
    /// Its fields, as `rules.set` takes them.
    pub rule: Rule,
    /// The numbers behind it.
    pub evidence: String,
    /// How often it would have fired.
    pub replay: Replay,
    /// It is stored already, as a draft or a dismissed one.
    pub stored: bool,
}

/// The rules proposed for a project.
#[derive(Debug, Clone, Default, PartialEq, Serialize)]
pub struct Drafts {
    /// When they were computed (Unix seconds); 0 when they never were.
    pub at: i64,
    /// Whole days of history there are, at most [`replay::DAYS`].
    pub history_days: i64,
    /// False when a draft may be missing: the time ran out, or something
    /// could not be read.
    pub complete: bool,
    /// The drafts.
    pub drafts: Vec<Draft>,
}

/// A key made from a route, a host or a feature.
fn slug(prefix: &str, name: &str) -> String {
    let mut out = String::from(prefix);
    for c in name.chars().take(60) {
        if c.is_ascii_alphanumeric() {
            out.push(c.to_ascii_lowercase());
        } else if !out.ends_with('-') {
            out.push('-');
        }
    }
    out.trim_end_matches('-').to_owned()
}

/// Give each plan its own key. Two names may make the same one
/// (`/a-b` and `/a/b`): the second gets the start of its name's hash, the
/// same at each read.
fn distinct(plans: &mut Vec<Plan>) {
    let mut seen: Vec<(String, Option<String>)> = Vec::new();
    plans.retain_mut(|p| {
        let subject = p.rule.subject.clone();
        let Some((_, first)) = seen.iter().find(|(k, _)| *k == p.key) else {
            seen.push((p.key.clone(), subject));
            return true;
        };
        if *first == subject {
            // The same route under two features: one rule.
            return false;
        }
        let hash = crate::commands::short_hash(subject.as_deref().unwrap_or_default());
        let own = format!("{}-{}", p.key, hash.get(..6).unwrap_or(&hash));
        if seen.iter().any(|(k, _)| *k == own) {
            return false;
        }
        seen.push((own.clone(), subject));
        p.key = own;
        true
    });
}

/// `v` rounded up to one decimal: the edge of the history stays under it.
fn up(v: f64) -> f64 {
    (v * 10.0).ceil() / 10.0
}

/// What to propose, before anything is read.
struct Plan {
    key: String,
    rule: Rule,
}

/// Everything that could be proposed for the project, in order, and
/// whether all of it could be read.
async fn plans<H: Host>(host: &H, p: &Project, map: Option<&FeatureMap>) -> (Vec<Plan>, bool) {
    let mut out = vec![
        Plan {
            key: "silence".into(),
            rule: Rule {
                condition: Condition::Nothing,
                ..Rule::default()
            },
        },
        Plan {
            key: "errors".into(),
            rule: Rule {
                measure: Measure::ErrorSessions,
                window_minutes: 1440,
                ..Rule::default()
            },
        },
        Plan {
            key: "new-errors".into(),
            rule: Rule {
                measure: Measure::NewError,
                window_minutes: 1440,
                ..Rule::default()
            },
        },
    ];
    let features = map.map(|m| m.features.as_slice()).unwrap_or_default();
    for r in features.iter().flat_map(|f| &f.server).take(MAX_ROUTES) {
        out.push(Plan {
            key: slug("route-", r),
            rule: Rule {
                measure: Measure::Route5xx,
                subject: Some(r.clone()),
                ..Rule::default()
            },
        });
    }
    let hosts = crate::dependencies::list(
        host.query(),
        &p.id,
        crate::maintenance::PRODUCTION,
        replay::DAYS,
    )
    .await;
    let read = hosts.is_ok();
    let hosts = hosts.unwrap_or_default();
    for d in hosts.into_iter().take(MAX_HOSTS) {
        out.push(Plan {
            key: slug("host-", &d.host),
            rule: Rule {
                measure: Measure::DependencyFailures,
                subject: Some(d.host),
                ..Rule::default()
            },
        });
    }
    for f in features
        .iter()
        .filter(|f| f.success.is_some())
        .take(MAX_SUCCESSES)
    {
        out.push(Plan {
            key: slug("success-", &f.key),
            rule: Rule {
                measure: Measure::SuccessEvent,
                subject: Some(f.key.clone()),
                condition: Condition::Nothing,
                ..Rule::default()
            },
        });
    }
    out.extend(targets(features));
    // Unread is not without a target: the draft says it ([`propose`]).
    if !matches!(production_target(host, p), Ok(None)) {
        out.push(Plan {
            key: "error-budget".into(),
            rule: Rule {
                measure: Measure::ErrorBudget,
                condition: Condition::Below,
                ..Rule::default()
            },
        });
    }
    distinct(&mut out);
    (out, read)
}

/// The availability target of production, or why it cannot be read.
fn production_target<H: Host>(host: &H, p: &Project) -> Result<Option<f64>, MetaError> {
    crate::slo::read_target(host.meta(), &p.id, crate::maintenance::PRODUCTION)
}

/// One rule per target the map sets (#1112): the owner's own bar, over a
/// week, with a minimum sample whoever accepts it can change.
fn targets(features: &[Feature]) -> Vec<Plan> {
    let mut out = Vec::new();
    for f in features {
        for (name, target) in f.targets.entries() {
            let Some((measure, condition)) = super::features::of_target(name) else {
                continue;
            };
            out.push(Plan {
                key: slug("target-", &format!("{name} {}", f.key)),
                rule: Rule {
                    measure,
                    subject: Some(f.key.clone()),
                    condition,
                    value: Some(super::features::rule_value(measure, target)),
                    window_minutes: super::MAX_WINDOW,
                    min_sample: u32::try_from(super::features::needed(measure)).unwrap_or(0),
                    ..Rule::default()
                },
            });
        }
    }
    out.truncate(MAX_TARGETS);
    out
}

/// What the history says of a target: its last week, and how often it was
/// missed. The value is the map's, never the history's.
async fn against_target<H: Host>(
    host: &H,
    p: &Project,
    map: Option<&FeatureMap>,
    rule: &Rule,
    tz: chrono_tz::Tz,
    now: DateTime<Utc>,
) -> (String, Replay) {
    let show = |v| rule.measure.show(v, None);
    let mut told = format!(
        "The feature map sets this target: {}.",
        rule.value.map(show).unwrap_or_default()
    );
    let past = replay::history(host, p, map, rule, now).await;
    let unread = past.is_err();
    let h = past.ok().flatten();
    let last = h.as_ref().and_then(|h| h.got.last());
    told.push_str(&match last.and_then(|g| Some((g.value?, g.sample))) {
        Some((v, n)) => format!(
            " The last 7 days: {}, of {n} {}.",
            rule.measure.read(v, rule.value, None),
            rule.measure.sample().unwrap_or_default()
        ),
        None if unread => " The last 7 days could not be read.".to_owned(),
        None => " Not measured over the last 7 days.".to_owned(),
    });
    let r = match h {
        Some(h) => replay::over(rule, &h, tz, now),
        None => replay::replay(host, p, rule, tz, now).await,
    };
    (told, r)
}

/// The hours and days in which something happened at every occurrence:
/// the largest such block of whole hours, the same on each of its days.
fn steady(h: &History, tz: chrono_tz::Tz, now: DateTime<Utc>) -> Option<(Vec<String>, u8, u8)> {
    // Each local hour of the history, and whether anything happened in it.
    // The first and the last hour are cut short: left out.
    let mut seen: BTreeMap<(NaiveDate, u32), bool> = BTreeMap::new();
    let hour = Duration::hours(1);
    for (i, got) in h.got.iter().enumerate() {
        let t = h.grid.at(i as i64);
        if t < h.from + hour || t + hour > now {
            continue;
        }
        let local = t.with_timezone(&tz);
        *seen.entry((local.date_naive(), local.hour())).or_default() |=
            got.value.is_some_and(|v| v > 0.0);
    }
    let mut every: BTreeMap<(u32, u32), bool> = BTreeMap::new();
    for ((date, hour), on) in &seen {
        *every
            .entry((date.weekday().num_days_from_monday(), *hour))
            .or_insert(true) &= on;
    }
    let mut best: Option<(u32, u32, u32, u32)> = None;
    for set in 1u32..128 {
        let on = |hour: u32| {
            (0..7)
                .filter(|d| set & (1 << d) != 0)
                .all(|d| every.get(&(d, hour)).copied().unwrap_or(false))
        };
        let mut start = 0;
        for hour in 0..24 {
            if !on(hour) {
                start = hour + 1;
                continue;
            }
            let size = (hour + 1 - start) * set.count_ones();
            if best.is_none_or(|b| size > b.0) {
                best = Some((size, set, start, hour + 1));
            }
        }
    }
    let (_, set, from, to) = best?;
    let on = WEEK
        .iter()
        .enumerate()
        .filter(|(i, _)| set & (1 << i) != 0)
        .map(|(_, d)| (*d).to_owned())
        .collect();
    Some((on, u8::try_from(from).ok()?, u8::try_from(to).ok()?))
}

/// The longest silence of the history within the rule's hours, in
/// minutes; something outside them ends it too.
fn longest(rule: &Rule, h: &History) -> i64 {
    let hours = Hours::of(rule);
    let (mut run, mut most) = (0, 0);
    for (i, got) in h.got.iter().enumerate() {
        let t = h.grid.at(i as i64);
        if t < h.from {
            continue;
        }
        if got.value.is_some_and(|v| v > 0.0) {
            run = 0;
        } else if hours.always() || hours.open_at(t).is_some() {
            run += h.grid.step;
            most = most.max(run);
        }
    }
    most / 60
}

/// A silence longer than any of the history, on the hours that always
/// have something; all the time when no hour does.
fn silence(
    rule: &mut Rule,
    h: &History,
    tz: chrono_tz::Tz,
    now: DateTime<Utc>,
    past: &str,
) -> Option<String> {
    if !h.got.iter().any(|g| g.value.is_some_and(|v| v > 0.0)) {
        return None;
    }
    let what = match rule.measure {
        Measure::SuccessEvent => "a success",
        _ => "an event",
    };
    let mut told = format!("No hour of the week always had {what} {past}.");
    if let Some((on, from, to)) = steady(h, tz, now) {
        let all_day = from == 0 && to == 24;
        if !all_day {
            (rule.from_hour, rule.to_hour) = (Some(from), Some(to));
        }
        if on.len() < 7 {
            rule.days = on;
        }
        if !all_day || !rule.days.is_empty() {
            rule.tz = Some(tz.name().to_owned());
        }
        let which = if rule.days.is_empty() {
            "every day".to_owned()
        } else {
            days(&rule.days)
        };
        told = format!("There was {what} in every hour from {from} to {to}, {which}, {past}.");
    }
    let most = longest(rule, h);
    // Above the longest one by a step at least, in half hours.
    let window = (most + h.grid.step / 60 + 29) / 30 * 30;
    rule.window_minutes = u32::try_from(window)
        .ok()
        .filter(|w| (super::MIN_WINDOW..=super::MAX_WINDOW).contains(w))?;
    let long = u32::try_from(most).map(duration).unwrap_or_default();
    rule.validate().ok()?;
    Some(format!("{told} The longest silence then was {long}."))
}

/// Above the highest figure of the history.
fn highest(rule: &mut Rule, h: &History, past: &str) -> Option<String> {
    let mut windows = 0;
    let mut top: Option<(f64, i64)> = None;
    for (i, g) in h.got.iter().enumerate() {
        let Some(v) = g.value.filter(|_| h.grid.at(i as i64) >= h.from) else {
            continue;
        };
        windows += 1;
        if top.is_none_or(|t| v > t.0) {
            top = Some((v, g.sample));
        }
    }
    let (v, sample) = top?;
    let unit = rule.measure.sample().unwrap_or_default();
    let span = if rule.window_minutes >= 1440 {
        "days"
    } else {
        "hours"
    };
    let mut told = format!(
        "The highest of {windows} {span} {past} was {}, of {sample} {unit}.",
        rule.measure.read(v, None, rule.subject.as_deref())
    );
    let value = up(v);
    if value < 100.0 {
        rule.value = Some(value);
    } else {
        told.push_str(" Everything failed then: choose a value with the owner.");
    }
    Some(told)
}

/// A draft with its value left empty.
fn template(rule: &mut Rule, history_days: i64) -> String {
    if rule.condition == Condition::Nothing {
        // How long a silence lasts is a value too: none is made up.
        rule.condition = Condition::Below;
    }
    let had = match history_days {
        0 => "No full day of history yet".to_owned(),
        1 => "Only 1 day of history yet".to_owned(),
        n => format!("Only {n} days of history yet"),
    };
    format!("{had}: choose the value and the window with the owner.")
}

/// Complete one plan with the history. None: the history says nothing of
/// it.
///
/// # Errors
/// The history could not be read.
async fn fill<H: Host>(
    host: &H,
    p: &Project,
    map: Option<&FeatureMap>,
    rule: &mut Rule,
    tz: chrono_tz::Tz,
    now: DateTime<Utc>,
    past: &str,
) -> crate::Result<Option<(String, Replay)>> {
    if rule.measure == Measure::NewError {
        let since = now - Duration::days(replay::DAYS);
        let window = i64::from(rule.window_minutes) * 60;
        let list = read::first_errors(host.query(), &p.id, since, now, window).await?;
        let most = list.iter().map(|e| e.users).max().unwrap_or(0);
        rule.value = Some(most as f64);
        let told = match list.len() {
            0 => format!("No new error {past}."),
            n => format!(
                "{n} new errors {past}. The widest reached {} people in its first day.",
                number(most as f64)
            ),
        };
        let r = replay::replay(host, p, rule, tz, now).await;
        return Ok(Some((told, r)));
    }
    let Some(h) = replay::history(host, p, map, rule, now).await? else {
        return Ok(None);
    };
    let told = if rule.condition == Condition::Nothing {
        silence(rule, &h, tz, now, past)
    } else {
        highest(rule, &h, past)
    };
    Ok(told.map(|told| (told, replay::over(rule, &h, tz, now))))
}

/// The rules proposed for `p` at `now`, with hours in `tz`; only the one
/// of key `only` when it is given. At most one grouped read per draft
/// (two for new errors), and none is started after [`MAX_TIME`].
pub async fn propose<H: Host>(
    host: &H,
    p: &Project,
    only: Option<&str>,
    tz: chrono_tz::Tz,
    now: DateTime<Utc>,
) -> Drafts {
    let started = Instant::now();
    let since = now - Duration::days(replay::DAYS);
    let Ok(first) = read::first_event(host.query(), &p.id, since, now).await else {
        // Not read is not a new app: nothing is proposed.
        return Drafts {
            at: now.timestamp(),
            ..Drafts::default()
        };
    };
    let history_days = first.map_or(0, |t| replay::whole_days(t, now).min(replay::DAYS));
    let map = host.feature_map(&p.id).await.map(|(m, _)| m);
    let (plans, read) = plans(host, p, map.as_ref()).await;
    let mut out = Drafts {
        at: now.timestamp(),
        history_days,
        complete: read && (map.is_some() || !has_map(host.meta(), &p.id)),
        drafts: Vec::new(),
    };
    let past = format!("over the last {history_days} days");
    for Plan { key, mut rule } in plans {
        if only.is_some_and(|k| k != key) {
            continue;
        }
        if started.elapsed() > MAX_TIME {
            out.complete = false;
            break;
        }
        let (evidence, replay) = if rule.measure == Measure::ErrorBudget {
            // How early to be warned is a choice, whatever the history.
            let told = if production_target(host, p).is_err() {
                crate::slo::TARGETS_UNREAD.to_owned()
            } else {
                let c = budget(host.meta(), &p.id, &rule, now);
                format!(
                    "Production has an availability target; now: {}. Choose how many days ahead to be told.",
                    c.text
                )
            };
            (told, replay::replay(host, p, &rule, tz, now).await)
        } else if rule.measure.by_feature() {
            against_target(host, p, map.as_ref(), &rule, tz, now).await
        } else if history_days < MIN_DAYS {
            let told = template(&mut rule, history_days);
            (told, replay::replay(host, p, &rule, tz, now).await)
        } else {
            match fill(host, p, map.as_ref(), &mut rule, tz, now, &past).await {
                Ok(Some(x)) => x,
                Ok(None) => continue,
                Err(_) => {
                    out.complete = false;
                    continue;
                }
            }
        };
        rule.state = State::Draft;
        out.drafts.push(Draft {
            words: rule.words(),
            key,
            rule,
            evidence,
            replay,
            stored: false,
        });
    }
    out
}

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used)]
    use super::super::check_key;
    use super::*;

    #[test]
    fn a_key_is_made_from_any_name() {
        assert_eq!(
            slug("route-", "POST /api/orders/{id}"),
            "route-post-api-orders-id"
        );
        assert_eq!(
            slug("host-", "api.pay.example:443"),
            "host-api-pay-example-443"
        );
        let long = slug("route-", &"GET /é/".repeat(40));
        check_key(&long).unwrap();
    }

    #[test]
    fn two_routes_that_make_one_key_both_get_a_draft() {
        let plan = |route: &str| Plan {
            key: slug("route-", route),
            rule: Rule {
                subject: Some(route.into()),
                ..Rule::default()
            },
        };
        let made = || {
            let mut all = vec![
                plan("GET /a-b"),
                plan("GET /a/b"),
                plan("GET /a-b"),
                plan("GET /c"),
            ];
            distinct(&mut all);
            all.into_iter().map(|p| p.key).collect::<Vec<_>>()
        };
        let keys = made();
        assert_eq!(keys.len(), 3, "a route named twice is one: {keys:?}");
        assert_eq!((&*keys[0], &*keys[2]), ("route-get-a-b", "route-get-c"));
        assert_ne!(keys[0], keys[1]);
        for k in &keys {
            check_key(k).unwrap();
        }
        assert_eq!(keys, made(), "the same at each read");
    }

    #[test]
    fn a_value_is_rounded_above_what_was_seen() {
        for v in [0.0, 0.3, 4.01, 40.0, 99.9] {
            assert!(up(v) >= v, "{v}");
            assert!(up(v) - v < 0.11, "{v}");
        }
    }
}
