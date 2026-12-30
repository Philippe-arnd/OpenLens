//! How often a rule would have fired over the last weeks (#1141, D-202):
//! what a person reads before accepting a value. It stores nothing and
//! sends nothing.
//!
//! One grouped read gives the rule's figure in windows side by side; the
//! same judgement as the live pass then runs over them. Silence is
//! replayed every five minutes, as it is watched. The other rules are
//! replayed on windows that do not overlap, so a live rule, checked every
//! five minutes, may fire a little more often. A window is named by when it
//! is judged: task completion is read 30 minutes before it, as live
//! (D-252).

use chrono::{DateTime, Duration, Utc};
use openlens_featuremap::FeatureMap;
use openlens_meta::Project;
use openlens_meta::jobs::Job;
use serde::Serialize;

use super::hours::Hours;
use super::pass::{asks_reach, budget, holds, judge, reached, watching};
use super::points::{self, Point, Worst};
use super::read::{self, Ask, Got, Grid, Slot};
use super::{Against, Condition, Measure, Rule, Subject};
use crate::commands::Host;
use crate::commands::jobs::state_of;

/// Days replayed at most: four whole weeks.
pub const DAYS: i64 = 28;
/// The most windows one read holds (the query's rows).
const MAX_WINDOWS: i64 = 9_900;
/// Firings listed at most, the latest.
pub const MAX_LISTED: usize = 50;
/// Windows whose people out of reach are looked for at most, the latest:
/// each one is a read of its own.
const MAX_REACH: usize = 100;
/// How often silence is watched, in seconds.
const STEP: i64 = 300;

/// One time the rule would have fired.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct Firing {
    /// When it would have been announced (Unix seconds).
    pub start: i64,
    /// When it would have ended; none while it still fires.
    pub end: Option<i64>,
    /// The same in words, in the rule's zone (`Sat 28 Mar, 02:00 to …`).
    pub when: String,
}

/// What the replay of a rule says.
#[derive(Debug, Clone, Default, PartialEq, Serialize)]
pub struct Replay {
    /// It was read. False: `note` says why, and `times` says nothing.
    pub read: bool,
    /// First instant replayed (Unix seconds).
    pub from: i64,
    /// Whole days replayed.
    pub days: i64,
    /// How many windows had a verdict; those outside its hours, or with
    /// too small a sample, have none.
    pub checked: usize,
    /// How many times it would have fired.
    pub times: usize,
    /// Those times, the latest first, at most [`MAX_LISTED`].
    pub firings: Vec<Firing>,
    /// The worst value of each day for the condition, the oldest first, at
    /// most [`DAYS`]; a day on which nothing was judged has none.
    pub points: Vec<Point>,
    /// The limit, in the unit of the points.
    pub limit: Option<f64>,
    /// Why it was not read, or what limits it.
    pub note: Option<String>,
}

impl Replay {
    fn unread(why: &str) -> Self {
        Self {
            note: Some(why.to_owned()),
            ..Self::default()
        }
    }

    /// `3 times over 28 days`, or why it is not known.
    #[must_use]
    pub fn words(&self) -> String {
        if !self.read {
            return self
                .note
                .clone()
                .unwrap_or_else(|| "not replayed".to_owned());
        }
        let times = match self.times {
            0 => "It would not have fired".to_owned(),
            1 => "It would have fired once".to_owned(),
            n => format!("It would have fired {n} times"),
        };
        match self.days {
            0 => format!("{times} since the first event, less than a day ago"),
            1 => format!("{times} over the last day"),
            n => format!("{times} over the last {n} days"),
        }
    }
}

/// The windows of a rule's history and its figure in each.
pub(crate) struct History {
    pub grid: Grid,
    pub got: Vec<Got>,
    /// The first instant the rule may be judged at.
    pub from: DateTime<Utc>,
    /// The first event read, which may be older: what a change compares
    /// with starts there at the earliest.
    first: DateTime<Utc>,
}

/// The length of the windows a rule is replayed on.
fn step(rule: &Rule) -> i64 {
    if rule.condition != Condition::Nothing {
        return i64::from(rule.window_minutes) * 60;
    }
    // Statistics come in windows of ten minutes at most.
    if rule.measure == Measure::RouteRequests {
        2 * STEP
    } else {
        STEP
    }
}

/// How long before a window the one it is compared with starts.
fn back(rule: &Rule) -> i64 {
    match (rule.condition.compares(), rule.against) {
        (false, _) => 0,
        (true, Against::Previous) => i64::from(rule.window_minutes) * 60,
        (true, Against::Day) => 86_400,
        (true, Against::Week) => 7 * 86_400,
    }
}

/// Read the history of `rule` before `now`, at most [`DAYS`] days, once.
/// None: production sent nothing then.
pub(crate) async fn history<H: Host>(
    host: &H,
    p: &Project,
    map: Option<&FeatureMap>,
    rule: &Rule,
    now: DateTime<Utc>,
) -> crate::Result<Option<History>> {
    let step = step(rule);
    if back(rule) % step != 0 {
        return Err(crate::EngineError::InvalidFilter(
            "its window does not divide the day or the week it compares with",
        ));
    }
    let oldest = now - Duration::seconds(DAYS * 86_400 + back(rule));
    let Some(first) = read::first_event(host.query(), &p.id, oldest, now).await? else {
        return Ok(None);
    };
    // Windows start with the hours the rule watches, or end now.
    let end = Hours::of(rule).last_opening(now).unwrap_or(now);
    let after = (now - end).num_seconds() / step;
    let end = end + Duration::seconds(after * step);
    let n = ((end - oldest).num_seconds() / step).clamp(1, MAX_WINDOWS);
    let grid = Grid {
        origin: end - Duration::seconds(n * step),
        step,
        n,
    };
    let ask = Ask {
        measure: rule.measure,
        subject: rule.subject.clone(),
        slot: Slot {
            from: grid.origin,
            to: end,
        },
        floor: i64::from(rule.min_sample),
        lowest: rule.condition == Condition::Below,
    };
    let got = read::series(host.query(), &p.id, map, &ask, &grid).await?;
    let from = first.max(grid.origin).max(now - Duration::days(DAYS));
    Ok(Some(History {
        grid,
        got,
        from,
        first,
    }))
}

/// Leave out of `h` the people the app could not reach, as the live pass
/// does. True when there were more windows to look at than
/// [`MAX_REACH`]: the older ones still count everybody.
async fn leave_out<H: Host>(
    host: &H,
    p: &Project,
    rule: &Rule,
    h: &mut History,
) -> crate::Result<bool> {
    if rule.measure != Measure::FailedRequests {
        return Ok(false);
    }
    let mut looked = 0;
    for i in read::traced(host.query(), &p.id, &h.grid).await? {
        let slot = Slot {
            from: h.grid.at(i),
            to: h.grid.at(i + 1),
        };
        let Some(got) = usize::try_from(i).ok().and_then(|i| h.got.get_mut(i)) else {
            continue;
        };
        if !asks_reach(rule, got) {
            continue;
        }
        if looked == MAX_REACH {
            return Ok(true);
        }
        looked += 1;
        reached(host.query(), &p.id, slot, got).await;
    }
    Ok(false)
}

/// A time the rule fires, from its start to its end; none while it lasts.
type Span = (DateTime<Utc>, Option<DateTime<Utc>>);

/// When the rule would have fired, as spans of announced time.
struct Fired {
    spans: Vec<Span>,
    wait: Duration,
    since: Option<DateTime<Utc>>,
    checked: usize,
    worst: Worst,
}

impl Fired {
    /// `tz` is used when the rule names no zone.
    fn new(rule: &Rule, tz: chrono_tz::Tz) -> Self {
        let own = rule.tz.as_deref().and_then(|t| t.parse().ok());
        Self {
            spans: Vec::new(),
            wait: Duration::minutes(i64::from(rule.wait_minutes)),
            since: None,
            checked: 0,
            worst: Worst::new(rule, own.unwrap_or(tz)),
        }
    }

    /// The rule fires (`Some(true)`), does not (`Some(false)`), or gives
    /// no verdict at `t`.
    fn see(&mut self, t: DateTime<Utc>, fires: Option<bool>) {
        self.checked += usize::from(fires.is_some());
        match fires {
            Some(true) => {
                let since = *self.since.get_or_insert(t);
                let open = self.spans.last().is_some_and(|s| s.1.is_none());
                if !open && t - since >= self.wait {
                    self.spans.push((t, None));
                }
            }
            Some(false) => {
                self.since = None;
                if let Some(s) = self.spans.last_mut()
                    && s.1.is_none()
                {
                    s.1 = Some(t);
                }
            }
            None => {}
        }
    }
}

/// Run `rule` over its history, up to `now`.
fn run(rule: &Rule, h: &History, tz: chrono_tz::Tz, now: DateTime<Utc>) -> Fired {
    if rule.condition == Condition::Nothing {
        return silence(rule, h, tz, now);
    }
    let mut fired = Fired::new(rule, tz);
    let hours = Hours::of(rule);
    let shift = back(rule) / h.grid.step.max(1);
    for i in 0..h.grid.n {
        let (start, end) = (h.grid.at(i), h.grid.at(i + 1));
        if start < h.from || end > now {
            continue;
        }
        let get = |i: i64| usize::try_from(i).ok().and_then(|i| h.got.get(i));
        let Some(got) = get(i) else { continue };
        let base = if rule.condition.compares() {
            // Compared with a time before the first event: no verdict.
            let j = i - shift;
            let Some(b) = get(j).filter(|_| h.grid.at(j) >= h.first) else {
                continue;
            };
            Some(b)
        } else {
            None
        };
        // Within the hours for the whole window, or, for a day or more,
        // when it ends within them.
        let on = hours.always()
            || if h.grid.step >= 86_400 {
                watching(rule, end)
            } else {
                hours.open_at(start).is_some_and(|(_, close)| end <= close)
            };
        let check = judge(rule, got, base);
        let verdict = holds(rule, &check).filter(|firing| on || !firing);
        fired.see(end, verdict);
        if let Some(v) = points::judged(rule, &check).filter(|_| on) {
            fired.worst.see(end, v);
        }
    }
    fired
}

/// Silence, watched every step: nothing since the instant that leaves the
/// rule's window of watched time.
fn silence(rule: &Rule, h: &History, tz: chrono_tz::Tz, now: DateTime<Utc>) -> Fired {
    let mut fired = Fired::new(rule, tz);
    let hours = Hours::of(rule);
    let window = i64::from(rule.window_minutes) * 60;
    // The end of the last window with something in it.
    let mut heard = h.from;
    // The seconds watched since.
    let mut length = 0;
    for (i, got) in h.got.iter().enumerate() {
        let i = i as i64;
        let (start, t) = (h.grid.at(i), h.grid.at(i + 1));
        if t > now || t <= h.from {
            continue;
        }
        if got.value.is_some_and(|v| v > 0.0) {
            heard = t;
            length = 0;
            fired.see(t, Some(false));
            if watching(rule, t) {
                fired.worst.see(t, 0.0);
            }
            continue;
        }
        if hours.always() || hours.open_at(start).is_some() {
            length += (t - start.max(heard)).num_seconds();
        }
        if !watching(rule, t) {
            continue;
        }
        fired.worst.see(t, (length / 60) as f64);
        // Not silent long enough: nothing fires, and nothing ends.
        let silent = (t - heard).num_seconds() >= window
            && hours.since(t, window).is_some_and(|s| heard <= s);
        if silent {
            fired.see(t, Some(true));
        } else {
            fired.checked += 1;
        }
    }
    fired
}

/// Days from `from` to `now`; a busy app's first event comes minutes after
/// the start of the read, which is not a day less.
pub(crate) fn whole_days(from: DateTime<Utc>, now: DateTime<Utc>) -> i64 {
    (now - from + Duration::hours(1)).num_days()
}

/// A firing in words, in the zone `tz`.
fn when(start: DateTime<Utc>, end: Option<DateTime<Utc>>, tz: chrono_tz::Tz) -> String {
    let say = |t: DateTime<Utc>| t.with_timezone(&tz).format("%a %-d %b, %H:%M").to_string();
    match end {
        Some(e) => format!("{} to {}", say(start), say(e)),
        None => format!("{}, still now", say(start)),
    }
}

fn told(rule: &Rule, from: DateTime<Utc>, now: DateTime<Utc>, f: Fired) -> Replay {
    let tz = f.worst.tz();
    if f.checked == 0 {
        return Replay::unread(
            "Nothing to judge in the history: no full window, or too small a sample",
        );
    }
    Replay {
        read: true,
        checked: f.checked,
        from: from.timestamp(),
        days: whole_days(from, now),
        times: f.spans.len(),
        firings: f
            .spans
            .into_iter()
            .rev()
            .take(MAX_LISTED)
            .map(|(a, b)| Firing {
                start: a.timestamp(),
                end: b.map(|b| b.timestamp()),
                when: when(a, b, tz),
            })
            .collect(),
        points: f.worst.points(DAYS as usize),
        limit: points::limit(rule),
        note: None,
    }
}

/// The replay of `rule` from a history already read.
pub(crate) fn over(rule: &Rule, h: &History, tz: chrono_tz::Tz, now: DateTime<Utc>) -> Replay {
    if rule.value.is_none() && rule.condition != Condition::Nothing {
        return Replay::unread("No value yet: choose one to see how often it would have fired");
    }
    told(rule, h.from, now, run(rule, h, tz, now))
}

/// The times a rule on jobs is announced, from the `spans` in which one job
/// is over its value. As live: one incident while any job is, opened in the
/// rule's hours, and announced after its wait.
fn announced(rule: &Rule, mut spans: Vec<Span>, now: DateTime<Utc>) -> Vec<Span> {
    spans.sort();
    let mut joined: Vec<Span> = Vec::new();
    for (start, end) in spans {
        match joined.last_mut() {
            Some(last) if last.1.is_none_or(|e| start <= e) => {
                last.1 = last.1.zip(end).map(|(a, b)| a.max(b));
            }
            _ => joined.push((start, end)),
        }
    }
    let wait = Duration::minutes(i64::from(rule.wait_minutes));
    // The first check from `t` on that is in the rule's hours.
    let watched = |mut t: DateTime<Utc>, end: Option<DateTime<Utc>>| {
        while end.map_or(t <= now, |e| t < e) {
            if watching(rule, t) {
                return Some(t);
            }
            t += Duration::seconds(STEP);
        }
        None
    };
    joined
        .into_iter()
        .filter_map(|(start, end)| {
            let opened = watched(start, end)?;
            Some((watched(opened + wait, end)?, end))
        })
        .collect()
}

/// The replay of a rule on jobs, over the check-ins kept: each one is
/// judged until the next.
fn jobs(
    rule: &Rule,
    all: &[Job],
    tz: chrono_tz::Tz,
    since: DateTime<Utc>,
    now: DateTime<Utc>,
) -> Replay {
    let limit = rule.value.unwrap_or(f64::NAN);
    let at = |t: i64| DateTime::from_timestamp(t, 0).unwrap_or(now);
    let mut f = Fired::new(rule, tz);
    let mut first = now;
    for job in super::jobs::watched(rule, all) {
        // Under the rule's minimum of runs, a job is not judged.
        for n in (rule.min_sample as usize).max(1)..=job.runs.len() {
            let so_far = Job {
                runs: job.runs.get(..n).unwrap_or_default().to_vec(),
                ..job.clone()
            };
            let Some(last) = so_far.runs.last().map(|r| r.at) else {
                continue;
            };
            let next = job.runs.get(n).map(|r| r.at);
            let end = next.unwrap_or_else(|| now.timestamp());
            if end < since.timestamp() {
                continue;
            }
            let s = state_of(&so_far, end);
            let Some(v) = super::jobs::share(rule.measure, &s, end) else {
                continue;
            };
            first = first.min(at(last).max(since));
            f.checked += 1;
            // A gap grows until the next run: each day is judged at its end.
            let (mut day, stop) = (at(last).max(since), at(end));
            loop {
                day = f.worst.day_end(day).min(stop);
                if let Some(v) = super::jobs::share(rule.measure, &s, day.timestamp()) {
                    f.worst.see(day, v);
                }
                if day >= stop {
                    break;
                }
            }
            if v > limit {
                let late = match rule.measure {
                    Measure::JobGap => (s.every.unwrap_or(0) as f64 * limit / 100.0).round() as i64,
                    _ => 0,
                };
                f.spans.push((at(last + late), next.map(at)));
            }
        }
    }
    f.spans = announced(rule, std::mem::take(&mut f.spans), now);
    told(rule, first, now, f)
}

/// The replay of `rule` over the last [`DAYS`] days before `now`; its
/// dates in the rule's zone, else in `tz`.
pub async fn replay<H: Host>(
    host: &H,
    p: &Project,
    rule: &Rule,
    tz: chrono_tz::Tz,
    now: DateTime<Utc>,
) -> Replay {
    if rule.value.is_none() && rule.condition != Condition::Nothing {
        return Replay::unread("No value yet: choose one to see how often it would have fired");
    }
    let since = now - Duration::days(DAYS);
    match rule.measure {
        Measure::ErrorBudget => {
            let mut f = Fired::new(rule, tz);
            for back in (0..DAYS).rev() {
                let t = now - Duration::days(back);
                let c = budget(host.meta(), &p.id, rule, t);
                f.see(t, holds(rule, &c));
                if let Some(v) = points::judged(rule, &c) {
                    f.worst.see(t, v);
                }
            }
            told(rule, since, now, f)
        }
        Measure::JobGap | Measure::JobTime => {
            let Ok(all) = host.meta().jobs(&p.id) else {
                return Replay::unread("The history could not be read");
            };
            jobs(rule, &all, tz, since, now)
        }
        Measure::NewError => {
            let window = i64::from(rule.window_minutes) * 60;
            let first = read::first_event(host.query(), &p.id, since, now).await;
            let errors = read::first_errors(host.query(), &p.id, since, now, window).await;
            let (Ok(Some(first)), Ok(list)) = (first, errors) else {
                return Replay::unread("No history could be read");
            };
            let limit = rule.value.unwrap_or(f64::NAN);
            let mut at: Vec<DateTime<Utc>> = list
                .iter()
                .filter(|e| e.users as f64 > limit)
                .filter_map(|e| DateTime::from_timestamp(e.first, 0))
                .collect();
            at.sort();
            let mut f = Fired::new(rule, tz);
            let from = first.max(since);
            // A day without a new error counts none. Half days: no change of
            // the clocks skips one.
            let mut t = now;
            while t > from {
                f.worst.see(t, 0.0);
                t -= Duration::hours(12);
            }
            for e in &list {
                if let Some(t) = DateTime::from_timestamp(e.first, 0) {
                    f.worst.see(t, e.users as f64);
                }
            }
            f.checked = list.len().max(1);
            f.spans = at.into_iter().map(|t| (t, Some(t))).collect();
            told(rule, from, now, f)
        }
        _ => {
            let map = if rule.measure.subject() == Subject::Feature {
                host.feature_map(&p.id).await.map(|(m, _)| m)
            } else {
                None
            };
            match history(host, p, map.as_ref(), rule, now).await {
                Ok(Some(mut h)) => {
                    let Ok(cut) = leave_out(host, p, rule, &mut h).await else {
                        return Replay::unread("The history could not be read");
                    };
                    let mut r = over(rule, &h, tz, now);
                    if cut && r.read {
                        r.note = Some(format!(
                            "People the app could not reach are left out of the latest {MAX_REACH} windows with failed requests only: before them, the rule may have fired less often"
                        ));
                    }
                    r
                }
                Ok(None) => Replay::unread("No history yet: production sent no event"),
                Err(crate::EngineError::InvalidFilter(why)) => {
                    Replay::unread(&format!("Not replayed ({why})"))
                }
                Err(_) => Replay::unread("The history could not be read"),
            }
        }
    }
}
