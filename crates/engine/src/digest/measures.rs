//! What a week measures (#1444): the measures Home follows and those with a
//! goal, each over the week and the seven days before. A share comes with
//! the 95% range of its change, which says how sure the numbers are. Nothing
//! here says whether a change is good (D-200).

use std::collections::{BTreeMap, HashMap};

use openlens_featuremap::FeatureMap;
use openlens_query::QueryEngine;
use serde::Serialize;
use serde_json::{Map, Value};

use super::Digest;
use crate::board_features::{self, ShareChange};
use crate::board_people::{self, People};
use crate::board_sessions::{SessionRows, success_features};
use crate::board_success::SuccessRows;
use crate::commands::Host;
use crate::goals::{self, Goal};
use crate::keylist::among;
use crate::performance;
use crate::ranges::Range;
use crate::{Filters, Result, Span, int, lookups, shares, source, text, vitals};

/// Said of a goal's measure that no week gives.
const NOT_BY_WEEK: &str = "not measured by calendar week, its goal says where it stands";

/// A measure over a week and the seven days before.
#[derive(Debug, Clone, Default, PartialEq, Serialize)]
pub struct Measure {
    /// `active_people`, `error_rate`, `performance`, or the KPI of a goal.
    pub kpi: String,
    /// Its name.
    pub name: String,
    /// The values are shares, 0 to 1.
    pub share: bool,
    /// The week's value; none when nothing was counted.
    pub now: Option<f64>,
    /// What a share is taken of.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub of: Option<i64>,
    /// The value of the seven days before.
    pub before: Option<f64>,
    /// What that share is taken of.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub of_before: Option<i64>,
    /// The change: a difference for a share (0.05 is five points more), else
    /// relative to the value before.
    pub change: Option<f64>,
    /// The 95% range of a share's change. None for a count, and when people
    /// are those of an average day.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub range: Option<Range>,
    /// The range leaves zero out; none without a range.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub clear: Option<bool>,
    /// The target of the running goal on it; none for a past week.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub target: Option<f64>,
    /// Why there is no value.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub note: Option<&'static str>,
}

/// A count and what it is out of.
type Part = (i64, i64);

fn ratio((k, n): Part) -> Option<f64> {
    (n > 0).then(|| k.clamp(0, n) as f64 / n as f64)
}

impl Measure {
    fn named(kpi: &str) -> Self {
        let (name, _, share) = goals::kpi_info(kpi);
        Self {
            kpi: kpi.to_owned(),
            name,
            share,
            ..Self::default()
        }
    }

    /// A share of `now` against `before`. `once`: each thing is counted once.
    fn of_parts(kpi: &str, now: Part, before: Part, once: bool) -> Self {
        let change = ShareChange::of(before, now, once);
        Self {
            share: true,
            now: ratio(now),
            of: Some(now.1),
            before: ratio(before),
            of_before: Some(before.1),
            change: change.map(|c| c.by),
            range: change.and_then(|c| c.range),
            clear: change.and_then(|c| c.clear),
            note: (now.1 == 0).then_some("nothing measured this week"),
            ..Self::named(kpi)
        }
    }

    /// A number that is no share.
    fn number(kpi: &str, now: Option<f64>, before: Option<f64>) -> Self {
        Self {
            now,
            before,
            change: now
                .zip(before)
                .filter(|(_, b)| *b > 0.0)
                .map(|(a, b)| (a - b) / b),
            note: now.is_none().then_some("nothing measured this week"),
            ..Self::named(kpi)
        }
    }

    fn show(&self, v: f64) -> String {
        match self.kpi.as_str() {
            _ if self.share => shares::words(v),
            "active_people" => format!("{v:.0}"),
            "lcp_p75" => vitals::show("LCP", v),
            "inp_p75" => vitals::show("INP", v),
            "cls_p75" => vitals::show("CLS", v),
            _ => format!("{v:.1}"),
        }
    }

    /// The week's value as people read it.
    #[must_use]
    pub fn value(&self) -> Option<String> {
        self.now.map(|v| self.show(v))
    }

    /// The value of the seven days before, as people read it.
    #[must_use]
    pub fn value_before(&self) -> Option<String> {
        self.before.map(|v| self.show(v))
    }

    /// The change, signed: points for a share, how many for people, else a
    /// percentage. None without a value on both sides.
    #[must_use]
    pub fn moved(&self) -> Option<String> {
        let by = self.change?;
        let said = if self.share {
            format!("{:+.1} points", by * 100.0)
        } else if self.kpi == "active_people" {
            format!("{:+.0}", self.now? - self.before?)
        } else {
            format!("{:+.0}%", by * 100.0)
        };
        Some(said.replacen('-', "−", 1))
    }

    /// The change goes the way people want for this measure: fewer sessions
    /// with errors, more tasks finished. None without a change.
    #[must_use]
    pub fn wanted(&self) -> Option<bool> {
        let up = goals::kpi_info(&self.kpi).1;
        self.change
            .filter(|by| *by != 0.0)
            .map(|by| (by > 0.0) == up)
    }

    /// Its values, without what is known of the change.
    fn values(&self) -> String {
        let Some(now) = self.now else {
            return self.note.unwrap_or("not measured").to_owned();
        };
        match self.before {
            Some(before) => format!("{}, {} the week before", self.show(now), self.show(before)),
            None => format!("{}, not measured the week before", self.show(now)),
        }
    }

    /// `4.2%, 5.1% the week before, no clear change`.
    #[must_use]
    pub fn brief(&self) -> String {
        let unclear = if self.clear == Some(false) {
            ", no clear change"
        } else {
            ""
        };
        format!("{}{unclear}", self.values())
    }

    /// [`Self::brief`], with the change, its range and the target.
    #[must_use]
    pub fn words(&self) -> String {
        let change = match (self.change, self.range) {
            (Some(by), Some(r)) => format!(
                " ({:+.1} points, 95% range {:+.1} to {:+.1})",
                by * 100.0,
                r.low * 100.0,
                r.high * 100.0
            ),
            (Some(by), None) if self.share => format!(" ({:+.1} points)", by * 100.0),
            (Some(by), None) => format!(" ({:+.0}%)", by * 100.0),
            _ => String::new(),
        };
        let target = self.target.map_or_else(String::new, |t| {
            let t = if self.share {
                shares::limit(t)
            } else {
                self.show(t)
            };
            format!(". Target {t}")
        });
        format!("{}{change}{target}", self.brief())
    }
}

/// The people behind the features of the goals, over a span.
#[derive(Default)]
struct Used {
    used: HashMap<String, i64>,
    done: HashMap<String, i64>,
}

impl Used {
    fn of(rows: &[Map<String, Value>]) -> Self {
        let kind = |kind: &str| {
            rows.iter()
                .filter(|r| text(r, "kind").as_deref() == Some(kind))
                .filter_map(|r| Some((text(r, "key")?, int(r, "n"))))
                .collect()
        };
        Self {
            used: kind("use"),
            done: kind("done"),
        }
    }

    fn users(&self, key: &str) -> i64 {
        self.used.get(key).copied().unwrap_or(0)
    }

    /// Those who finished it, never more than its users: two features can
    /// share an event.
    fn finished(&self, key: &str, event: &str) -> Part {
        let used = self.users(key);
        let done = self.done.get(event).copied().unwrap_or(0);
        (done.min(used), used)
    }
}

/// The measures of the week of `d`, whose people and Web Vitals are read
/// already, and the parts that could not be read.
pub(crate) async fn read<H: Host>(
    host: &H,
    project: &str,
    d: &Digest,
) -> (Vec<Measure>, Vec<&'static str>) {
    let mut unread = Vec::new();
    let goals = crate::commands::goals::open(host.meta(), project).unwrap_or_else(|_| {
        unread.push("the measures with a goal");
        Vec::new()
    });
    let mut targets: BTreeMap<&str, f64> = BTreeMap::new();
    for g in &goals {
        targets.entry(g.kpi.as_str()).or_insert(g.target);
    }
    let map = host.feature_map(project).await;
    let map = map.as_ref().map(|(m, v)| (m, *v));
    let r = Reads {
        q: host.query(),
        project,
        map,
        d,
    };
    let (sessions, visits, features) = futures::join!(
        r.sessions(targets.contains_key("task_completion")),
        r.performance(),
        r.features(&goals),
    );
    let mut out = vec![people(d)];
    let sessions = sessions.unwrap_or_else(|_| {
        unread.push("the sessions with errors");
        Vec::new()
    });
    out.extend(sessions.iter().find(|m| m.kpi == "error_rate").cloned());
    match visits {
        Ok(m) => out.push(m),
        Err(_) => unread.push("the performance"),
    }
    let features = features.map_err(|_| unread.push("the features with a goal"));
    for kpi in targets.keys() {
        if out.iter().any(|m| m.kpi == **kpi) {
            continue;
        }
        let vital = |name: &str| {
            let v = d.vitals.iter().find(|v| v.name == name);
            Measure::number(kpi, v.map(|v| v.now), v.and_then(|v| v.before))
        };
        let by_feature = kpi.starts_with("success:") || kpi.starts_with("feature_adoption:");
        let found = match *kpi {
            "error_rate" => None,
            "bounce_rate" | "avg_secs" | "task_completion" => {
                sessions.iter().find(|m| m.kpi == **kpi).cloned()
            }
            "lcp_p75" => Some(vital("LCP")),
            "inp_p75" => Some(vital("INP")),
            "cls_p75" => Some(vital("CLS")),
            k if by_feature => match &features {
                Ok(read) => r.feature(k, read),
                Err(()) => None,
            },
            _ => Some(Measure {
                note: Some(NOT_BY_WEEK),
                ..Measure::named(kpi)
            }),
        };
        out.extend(found);
    }
    // The goals are those of now.
    if !d.week.past() {
        for m in &mut out {
            m.target = targets.get(m.kpi.as_str()).copied();
        }
    }
    (out, unread)
}

/// The active people, as the digest already counts them.
fn people(d: &Digest) -> Measure {
    let (now, before) = (d.users.now, d.users.before);
    Measure {
        name: if d.population.is_some() {
            "Active people a day"
        } else {
            "Active people"
        }
        .to_owned(),
        change: d.users.change(),
        ..Measure::number("active_people", Some(now as f64), Some(before as f64))
    }
}

/// What the reads share.
struct Reads<'a> {
    q: &'a QueryEngine,
    project: &'a str,
    map: Option<(&'a FeatureMap, i64)>,
    d: &'a Digest,
}

impl Reads<'_> {
    fn spans(&self) -> [Span; 2] {
        [self.d.week.span(), self.d.week.before()]
    }

    fn source(&self) -> (String, String) {
        let m = self.map.map(|(m, _)| m);
        (
            source(m),
            m.map_or_else(|| "role".to_owned(), |m| lookups(m).0),
        )
    }

    /// The closed days that `table` gives.
    async fn rolled(&self, table: &'static str) -> Result<Vec<chrono::NaiveDate>> {
        let (week, version) = (&self.d.week, self.map.map(|(_, v)| v));
        let (q, project) = (self.q, self.project);
        board_people::rolled_days_back(q, project, table, version, week.now(), week.back()).await
    }

    /// The measures of the sessions, with the task completion when a goal is
    /// on it: it reads a second table.
    async fn sessions(&self, completion: bool) -> Result<Vec<Measure>> {
        let f = Filters::default();
        let q = &self.q.with_params(&f.params()?);
        let (src, role) = self.source();
        let tasks = if completion {
            success_features(self.map.map(|(m, _)| m), None)?
        } else {
            None
        };
        let of_features = async {
            if tasks.is_some() {
                self.rolled("session_feature_day").await
            } else {
                Ok(Vec::new())
            }
        };
        let days = futures::try_join!(self.rolled("session_day"), of_features)?;
        let rows = SessionRows::of(&src, role, tasks.as_ref(), days, self.d.week.now());
        let [now, before] = self.spans();
        let (now, before) = (rows.sessions_sql(&f, now)?, rows.sessions_sql(&f, before)?);
        let (now, before) =
            futures::try_join!(q.sql(self.project, &now), q.sql(self.project, &before))?;
        let empty = Map::new();
        let now = now.rows.first().unwrap_or(&empty);
        let before = before.rows.first().unwrap_or(&empty);
        // The query gives the share: the count is back from it.
        let part = |r: &Map<String, Value>, share: &str| {
            let n = int(r, "sessions");
            let share = r.get(share).and_then(Value::as_f64).unwrap_or(0.0);
            ((share * n as f64).round() as i64, n)
        };
        let mean = |r: &Map<String, Value>| r.get("avg_secs").and_then(Value::as_f64);
        let mut out: Vec<Measure> = ["error_rate", "bounce_rate"]
            .iter()
            .map(|kpi| Measure::of_parts(kpi, part(now, kpi), part(before, kpi), true))
            .collect();
        out.push(Measure::number("avg_secs", mean(now), mean(before)));
        if completion {
            // Without success events, the sessions with a completed task, as
            // on the board (D-165).
            let (k, n) = if tasks.is_some() {
                ("completed", "started")
            } else {
                ("with_task", "ended")
            };
            let done = |r: &Map<String, Value>| (int(r, k), int(r, n));
            let (now, before) = (done(now), done(before));
            out.push(Measure::of_parts("task_completion", now, before, true));
        }
        Ok(out)
    }

    /// The share of the visits that did well (D-374).
    async fn performance(&self) -> Result<Measure> {
        let f = Filters::default();
        let q = &self.q.with_params(&f.params()?);
        let ((src, role), week) = (self.source(), &self.d.week);
        let reads = performance::Reads {
            src: &src,
            role: &role,
            back: week.back(),
            now: week.now(),
        };
        let spans = (week.span(), week.before());
        let read = performance::read(q, self.project, &f, &reads, spans, None).await?;
        let read = read.unwrap_or_default();
        let part = |v: &performance::Visits| (v.good, v.visits);
        let before = read.before.as_ref().map(part).unwrap_or_default();
        Ok(Measure {
            name: "Performance".to_owned(),
            ..Measure::of_parts("performance", part(&read.now), before, true)
        })
    }

    /// The people who used and finished the features, over both spans;
    /// nothing is read when no goal is on a feature.
    async fn features(&self, goals: &[Goal]) -> Result<[Used; 2]> {
        let on_one =
            |g: &Goal| g.kpi.starts_with("success:") || g.kpi.starts_with("feature_adoption:");
        let Some((m, _)) = self.map.filter(|_| goals.iter().any(on_one)) else {
            return Ok(<[Used; 2]>::default());
        };
        let f = Filters::default();
        let q = &self.q.with_params(&f.params()?);
        let daily = q.daily(self.project).await?;
        let (src, role) = self.source();
        let events: Vec<&str> = m
            .features
            .iter()
            .filter_map(|x| x.success.as_deref())
            .collect();
        let wanted = if events.is_empty() {
            None
        } else {
            Some(among("event", events)?)
        };
        let (people, successes) =
            futures::try_join!(self.rolled("person_day"), self.rolled("success_day"))?;
        let now = self.d.week.now();
        let people = People {
            src: &src,
            role: role.clone(),
            task: "feature IS NOT NULL",
            rolled: people,
            now,
        };
        let successes = SuccessRows {
            src: &src,
            role,
            rolled: successes,
            now,
        };
        let success = (&successes, wanted.as_deref());
        let [now, before] = self
            .spans()
            .map(|span| board_features::span_sql(&f, &people, success, span, daily));
        let (now, before) = (now?, before?);
        let (now, before) =
            futures::try_join!(q.sql(self.project, &now), q.sql(self.project, &before))?;
        Ok([Used::of(&now.rows), Used::of(&before.rows)])
    }

    /// The measure of a goal on a feature; its note when the map has none
    /// such.
    fn feature(&self, kpi: &str, [now, before]: &[Used; 2]) -> Option<Measure> {
        let (kind, named) = kpi.split_once(':')?;
        let missing = Measure {
            note: Some("the feature map has no such feature"),
            ..Measure::named(kpi)
        };
        let Some((m, _)) = self.map else {
            return Some(missing);
        };
        let key = m.current_key(named).unwrap_or(named);
        let Some(feature) = m.features.iter().find(|x| x.key == key) else {
            return Some(missing);
        };
        // An average of days counts nobody once.
        let once = self.d.population.is_none();
        let active = self.d.users.counted;
        let (now, before) = if kind == "success" {
            let Some(event) = feature.success.as_deref() else {
                return Some(Measure {
                    note: Some("the feature has no success event"),
                    ..missing
                });
            };
            (now.finished(key, event), before.finished(key, event))
        } else {
            ((now.users(key), active.0), (before.users(key), active.1))
        };
        Some(Measure::of_parts(kpi, now, before, once))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The same five points on 20 sessions and on 20,000: how sure the
    /// numbers are is what differs, and no limit is ours.
    #[test]
    fn a_share_whose_range_holds_zero_is_no_clear_change() {
        let small = Measure::of_parts("error_rate", (3, 20), (2, 20), true);
        let large = Measure::of_parts("error_rate", (3_000, 20_000), (2_000, 20_000), true);
        assert_eq!(small.change, large.change);
        assert_eq!((small.clear, large.clear), (Some(false), Some(true)));
        assert!(small.brief().ends_with("no clear change"), "{small:?}");
        assert!(!large.words().contains("clear"), "{}", large.words());
        assert!(large.words().contains("95% range +4."), "{}", large.words());
    }

    #[test]
    fn nothing_counted_is_not_zero() {
        let m = Measure::of_parts("performance", (0, 0), (4, 5), true);
        assert_eq!((m.now, m.change, m.range), (None, None, None));
        assert_eq!(m.brief(), "nothing measured this week");
        let first = Measure::of_parts("performance", (4, 5), (0, 0), true);
        assert!(first.brief().contains("not measured the week before"));
    }
}
