//! `evidence.budget` (#1100, D-245): what an app's traffic can teach,
//! before the change ships. For each way to measure a change, the smallest
//! one it would see in the days the caller has, and the days it needs to
//! see the change the caller expects. Options with their cost, never a
//! choice (D-200).
//!
//! The days are those [`crate::anytime`] needs, so what the budget
//! promises is what [`super::compare`] can then show.

use chrono::Duration;
use serde::Serialize;

use super::{Days, Measure, SUMS, Scope, day_of, ending, since, sums, today, units};
use crate::adjust::{Before, learn};
use crate::anytime::half_width;
use crate::clusters::{Sums, spread};
use crate::{EngineError, Result, float};

/// The days read to know the traffic: four whole weeks. The four before
/// them say how alike people stay.
pub const BASE_DAYS: i64 = 28;
/// The days a caller has when it names none.
pub const DEFAULT_DAYS: i64 = 28;
/// The chance to see a real change of the size expected, when the caller
/// names none: the usual power of a test.
pub const DEFAULT_POWER: f64 = 0.8;
/// The longest wait computed, in days.
pub const HORIZON: i64 = 365;

/// What the caller asks.
#[derive(Debug, Clone, Copy)]
pub struct Request {
    /// The size of change expected, as a share.
    pub effect: f64,
    /// The days the caller has.
    pub days: i64,
    /// The rate of false alarms accepted.
    pub false_alarm: f64,
    /// The chance to see a real change of that size.
    pub power: f64,
    /// The share of people who would get the flag.
    pub rollout: f64,
}

/// The traffic behind a measure.
#[derive(Debug, Clone, Copy, PartialEq, Default, Serialize)]
pub struct Traffic {
    /// Days read.
    pub days: i64,
    /// People in those days.
    pub people: i64,
    /// Units a day: sessions, tasks, measurements or answers.
    pub per_day: f64,
    /// The share now; none without a unit.
    pub rate: Option<f64>,
    /// How many times more it varies than independent units would.
    pub spread: f64,
    /// The share of the variance people's earlier days explain.
    pub explained: f64,
}

impl Traffic {
    fn new(s: &Sums, b: &Before, days: i64) -> Self {
        Self {
            days,
            people: s.people as i64,
            per_day: s.n / days.max(1) as f64,
            rate: s.counts().rate(),
            spread: spread(&[*s]),
            explained: learn(&[(*s, *b)]).map_or(0.0, |a| a.explained),
        }
    }

    /// The variance of one unit. The share is taken after four made-up
    /// trials, as [`crate::anytime`] does, so none seen is not no
    /// variance.
    fn unit_variance(&self) -> f64 {
        let n = self.per_day * self.days as f64;
        let p = (self.rate.unwrap_or(0.0) * n + 2.0) / (n + 4.0);
        p * (1.0 - p) * self.spread
    }
}

/// How two sides fill as days pass.
#[derive(Debug, Clone, Copy)]
enum Design {
    /// This share of the traffic on one side, the rest on the other.
    Split(f64),
    /// All of it since the change, against the days read before.
    BeforeAfter,
}

/// The standard normal value that `power` of draws stay under.
fn normal_quantile(power: f64) -> f64 {
    let (mut low, mut high) = (0.0, 6.0);
    for _ in 0..50 {
        let mid = f64::midpoint(low, high);
        // Above `mid`: half of what lies beyond it on both sides.
        if crate::stats::p_from_z(mid) / 2.0 > 1.0 - power {
            low = mid;
        } else {
            high = mid;
        }
    }
    low
}

/// The smallest true difference seen after `days` with the chance asked;
/// none without traffic.
fn detectable(t: &Traffic, design: Design, explained: f64, days: i64, r: &Request) -> Option<f64> {
    let n = t.per_day * days as f64;
    if n <= 0.0 {
        return None;
    }
    let sides = match design {
        Design::Split(p) => 1.0 / (n * p) + 1.0 / (n * (1.0 - p)),
        Design::BeforeAfter => 1.0 / (t.per_day * t.days as f64) + 1.0 / n,
    };
    let v = t.unit_variance() * sides * (1.0 - explained).max(0.01);
    Some(half_width(v, r.effect, r.false_alarm) + normal_quantile(r.power) * v.sqrt())
}

/// One way to measure a change, with its cost.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct Way {
    /// Its key.
    pub method: &'static str,
    /// What it is.
    pub what: &'static str,
    /// What it measures: a measure's key, or none when it is read.
    pub measure: Option<&'static str>,
    /// The smallest change it sees in the days asked, as a share; none
    /// when even the largest possible one would not show.
    pub detectable: Option<f64>,
    /// The days it needs for the change expected; none past
    /// [`HORIZON`].
    pub days_needed: Option<i64>,
}

/// A way of `method` on the traffic `t`. `reach` is the share of its units
/// the change touches: the others only dilute it.
fn way(
    (method, what): (&'static str, &'static str),
    measure: Measure,
    (t, reach): (&Traffic, f64),
    design: Design,
    explained: f64,
    r: &Request,
) -> Way {
    let seen = |days| {
        detectable(t, design, explained, days, r)
            .map(|d| d / reach)
            .filter(|d| *d <= 1.0)
    };
    Way {
        method,
        what,
        measure: Some(measure.key()),
        detectable: seen(r.days),
        days_needed: (1..=HORIZON).find(|d| seen(*d).is_some_and(|x| x <= r.effect)),
    }
}

/// The traffic a budget is made from.
#[derive(Debug, Clone, Copy, Default)]
pub struct Known {
    /// Behind the measure, on the feature when one is asked.
    pub measured: Traffic,
    /// Behind the measure on the whole app, when a feature is asked.
    pub everyone: Option<Traffic>,
    /// Behind the mood check's answers, unless they are the measure.
    pub answers: Option<Traffic>,
}

/// The ways to measure a change of `measure`, the quickest first (pure).
#[must_use]
pub fn ways(k: &Known, measure: Measure, r: &Request) -> Vec<Way> {
    let split = Design::Split(r.rollout);
    let whole = (&k.measured, 1.0);
    let mut out = vec![way(
        (
            "flag",
            "A flag given at random: the sessions with it against the others. With a feature, only the people who reached it count.",
        ),
        measure,
        whole,
        split,
        0.0,
        r,
    )];
    if k.measured.explained > 0.0 {
        out.push(way(
            (
                "flag_adjusted",
                "The same flag, with each person's earlier behaviour taken out (CUPED): `adjusted` in evidence_compare. The days before the flag must exist.",
            ),
            measure,
            whole,
            split,
            k.measured.explained,
            r,
        ));
    }
    if let Some(all) = k.everyone.as_ref().filter(|a| a.per_day > 0.0) {
        let reach = (k.measured.per_day / all.per_day).clamp(1e-6, 1.0);
        out.push(way(
            (
                "flag_everyone",
                "The flag read on the whole app: the people who never reach the feature dilute the change. Its size here is for those who do.",
            ),
            measure,
            (all, reach),
            split,
            0.0,
            r,
        ));
    }
    out.push(way(
        (
            "release",
            "The release against the 28 days before it. No flag to build, but another change or a season can explain the difference.",
        ),
        measure,
        whole,
        Design::BeforeAfter,
        0.0,
        r,
    ));
    if let Some(answers) = &k.answers {
        out.push(way(
            (
                "answers",
                "The mood check's Not great answers before and after the release: how people feel, not what they do. Needs the mood check on.",
            ),
            Measure::NotGreat,
            (answers, 1.0),
            Design::BeforeAfter,
            0.0,
            r,
        ));
    }
    out.sort_by_key(|w| {
        (
            w.days_needed.unwrap_or(HORIZON + 1),
            // Thousandths of a point are enough to order them.
            w.detectable.map_or(i64::MAX, |d| (d * 1e5) as i64),
        )
    });
    out.push(Way {
        method: "read_sessions",
        what: "Watch recorded sessions and read what users said (session_digest, feedback, record_feedback). It says why, not how much: no test.",
        measure: None,
        detectable: None,
        days_needed: None,
    });
    out
}

/// The budget.
#[derive(Debug, Clone, Serialize)]
pub struct Budget {
    /// Project id.
    pub project: String,
    /// Environment.
    pub environment: String,
    /// The measure's key.
    pub measure: &'static str,
    /// What it counts, in words.
    pub label: &'static str,
    /// The feature, when asked.
    pub feature: Option<String>,
    /// The size of change expected.
    pub effect: f64,
    /// The days the caller has.
    pub days: i64,
    /// The rate of false alarms accepted.
    pub false_alarm: f64,
    /// The chance to see a real change of that size.
    pub power: f64,
    /// The share of people who would get the flag.
    pub rollout: f64,
    /// The days the traffic was read on.
    pub read_on: Days,
    /// The traffic behind the measure.
    pub traffic: Traffic,
    /// Whether a test sees the change expected in the days asked.
    pub measurable: bool,
    /// The same in a sentence.
    pub summary: String,
    /// The ways to measure it, the quickest first.
    pub ways: Vec<Way>,
}

/// A size of change, in points.
#[must_use]
pub fn points(v: f64) -> String {
    let v = v * 100.0;
    if v < 1.0 {
        format!("{v:.2} points")
    } else {
        format!("{v:.1} points")
    }
}

/// Whether a test of `measure` sees the change in the days asked, and the
/// sentence that says so (pure).
#[must_use]
pub fn summary(ways: &[Way], measure: Measure, r: &Request) -> (bool, String) {
    let tests = || {
        ways.iter()
            .filter(move |w| w.measure == Some(measure.key()))
    };
    let (size, days) = (points(r.effect), r.days);
    if let Some((w, n)) = tests()
        .filter_map(|w| Some((w, w.days_needed?)))
        .min_by_key(|(_, n)| *n)
    {
        let by = format!("about {n} days with `{}`", w.method);
        return if n <= days {
            (true, format!("A change of {size} would show in {by}."))
        } else {
            (
                false,
                format!("Not measurable by a test in {days} days: a change of {size} needs {by}."),
            )
        };
    }
    let least = tests().filter_map(|w| w.detectable).reduce(f64::min);
    (
        false,
        match least {
            Some(d) => format!(
                "Not measurable by a test: a change of {size} would not show within a year at this traffic. In {days} days, the smallest that would is {}.",
                points(d)
            ),
            None => "Not measurable by a test: there is too little traffic behind this measure."
                .to_owned(),
        },
    )
}

/// The traffic behind the scope's measure over `now`, people's days
/// `before` included; the app was there for `days` of them.
async fn traffic(s: &Scope<'_>, now: Days, before: Days, days: i64) -> Result<Traffic> {
    let units = units(s, before.from, "false", None)?;
    let sql = format!(
        "WITH u AS ({units}) SELECT {SUMS}, {BEFORE} FROM ({people}) x",
        people = people("0", &now.holds("d"), &before),
    );
    let q = s.q.with_params(&s.f.params()?);
    let rows = q.sql(s.project, &sql).await?.rows;
    let Some(row) = rows.first() else {
        return Ok(Traffic::default());
    };
    Ok(Traffic::new(&sums(row), &before_sums(row), days))
}

/// How many of the days `now` the app was there for: an app younger than
/// them is not a quieter one.
async fn days_there(s: &Scope<'_>, now: Days) -> Result<i64> {
    let sql = format!(
        "SELECT min({}) AS d FROM events WHERE {}",
        s.f.day()?,
        since(s.f, now.from)?
    );
    let q = s.q.with_params(&s.f.params()?);
    let rows = q.sql(s.project, &sql).await?.rows;
    let first = rows
        .first()
        .and_then(|r| day_of(r, "d"))
        .unwrap_or(now.from);
    Ok(((now.to - first).num_days() + 1).clamp(1, now.count()))
}

/// One row per side and person from `u` ([`units`]): what they did where
/// `holds` (`k` of `n`), and in the days `before` (`k0` of
/// `n0`, with `m0` 1 when `mark` held).
pub(crate) fn people(side: &str, holds: &str, before: &Days) -> String {
    format!(
        "SELECT a.side AS side, a.k AS k, a.n AS n, \
         coalesce(b.k0, 0) AS k0, coalesce(b.n0, 0) AS n0, coalesce(b.m0, 0) AS m0 FROM \
         (SELECT side, uid, sum(k) AS k, sum(n) AS n FROM \
          (SELECT {side} AS side, uid, k, n FROM u WHERE {holds}) s \
          WHERE side IS NOT NULL GROUP BY side, uid) a LEFT JOIN \
         (SELECT uid, sum(k) AS k0, sum(n) AS n0, max(mark) AS m0 FROM u WHERE {} GROUP BY uid) b \
         ON a.uid = b.uid",
        before.holds("d")
    )
}

/// The columns of [`Before`], over the rows of [`people`].
pub(crate) const BEFORE: &str = "sum(CASE WHEN n0 > 0 THEN 1 ELSE 0 END) AS bp, \
     sum(k0) AS bk, sum(n0) AS bn, sum(k0 * k0) AS bkk, sum(k0 * n0) AS bkn, \
     sum(n0 * n0) AS bnn, sum(k * k0) AS bk_k, sum(k * n0) AS bk_n, \
     sum(n * k0) AS bn_k, sum(n * n0) AS bn_n";

/// A row of [`BEFORE`].
pub(crate) fn before_sums(r: &serde_json::Map<String, serde_json::Value>) -> Before {
    Before {
        people: float(r, "bp"),
        k: float(r, "bk"),
        n: float(r, "bn"),
        kk: float(r, "bkk"),
        kn: float(r, "bkn"),
        nn: float(r, "bnn"),
        k_k: float(r, "bk_k"),
        k_n: float(r, "bk_n"),
        n_k: float(r, "bn_k"),
        n_n: float(r, "bn_n"),
    }
}

/// Read the budget `r` of the scope `s`: two queries, one more for a
/// feature and one for the mood check's answers.
///
/// # Errors
/// When the measure cannot be read, or the events cannot be.
pub async fn read(s: &Scope<'_>, r: &Request) -> Result<Budget> {
    let now = ending(today(s.f) - Duration::days(1), BASE_DAYS);
    let before = ending(now.from - Duration::days(1), BASE_DAYS);
    let all = Scope {
        feature: None,
        ..*s
    };
    let mood = Scope {
        measure: Measure::NotGreat,
        ..*s
    };
    let days = days_there(s, now).await?;
    let (measured, everyone, answers) = futures::try_join!(
        traffic(s, now, before, days),
        async {
            match s.feature {
                Some(_) => traffic(&all, now, before, days).await.map(Some),
                None => Ok::<_, EngineError>(None),
            }
        },
        async {
            match s.measure {
                Measure::NotGreat => Ok::<_, EngineError>(None),
                _ => traffic(&mood, now, before, days).await.map(Some),
            }
        }
    )?;
    let known = Known {
        measured,
        everyone,
        answers,
    };
    let ways = ways(&known, s.measure, r);
    let (measurable, summary) = summary(&ways, s.measure, r);
    Ok(Budget {
        project: s.project.to_owned(),
        environment: s.f.environment.clone(),
        measure: s.measure.key(),
        label: s.measure.label(),
        feature: s.feature.map(str::to_owned),
        effect: r.effect,
        days: r.days,
        false_alarm: r.false_alarm,
        power: r.power,
        rollout: r.rollout,
        read_on: now,
        traffic: measured,
        measurable,
        summary,
        ways,
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::sim::Rng;

    fn traffic(per_day: f64, rate: f64) -> Traffic {
        Traffic {
            days: BASE_DAYS,
            people: 100,
            per_day,
            rate: Some(rate),
            spread: 1.0,
            explained: 0.0,
        }
    }

    fn ask(effect: f64, days: i64) -> Request {
        Request {
            effect,
            days,
            false_alarm: 0.05,
            power: DEFAULT_POWER,
            rollout: 0.5,
        }
    }

    fn find<'a>(w: &'a [Way], method: &str) -> &'a Way {
        w.iter().find(|w| w.method == method).unwrap()
    }

    fn budget(t: Traffic, r: &Request) -> Vec<Way> {
        let known = Known {
            measured: t,
            ..Known::default()
        };
        ways(&known, Measure::Errors, r)
    }

    #[test]
    fn more_traffic_or_a_larger_change_takes_fewer_days() {
        let days = |per_day, effect| {
            find(&budget(traffic(per_day, 0.2), &ask(effect, 28)), "flag").days_needed
        };
        let (some, more, larger) = (days(100.0, 0.05), days(400.0, 0.05), days(100.0, 0.1));
        assert!(more.unwrap() < some.unwrap() && larger.unwrap() < some.unwrap());
        let least = |n| find(&budget(traffic(100.0, 0.2), &ask(0.05, n)), "flag").detectable;
        assert!(least(56).unwrap() < least(14).unwrap());
        assert!((normal_quantile(0.8) - 0.8416).abs() < 1e-3);
    }

    /// #1100: too rare for the traffic is said, in those words.
    #[test]
    fn a_measure_too_rare_for_the_traffic_is_not_measurable_by_a_test() {
        let r = ask(0.01, 28);
        let (ok, text) = summary(&budget(traffic(2.0, 0.02), &r), Measure::Errors, &r);
        assert!(
            !ok && text.starts_with("Not measurable by a test"),
            "{text}"
        );
        let none = Traffic::default();
        let (ok, text) = summary(&budget(none, &r), Measure::Errors, &r);
        assert!(
            !ok && text.starts_with("Not measurable by a test"),
            "{text}"
        );
        let r = ask(0.1, 28);
        let (ok, text) = summary(&budget(traffic(500.0, 0.2), &r), Measure::Errors, &r);
        assert!(ok && text.contains("days"), "{text}");
        // Reading sessions is always there, and promises no number.
        let w = budget(none, &r);
        assert!(
            w.last()
                .is_some_and(|w| w.method == "read_sessions" && w.days_needed.is_none())
        );
    }

    #[test]
    fn earlier_days_and_the_people_reached_save_time() {
        let r = ask(0.05, 28);
        let known = Known {
            measured: Traffic {
                explained: 0.4,
                ..traffic(100.0, 0.2)
            },
            everyone: Some(traffic(1_000.0, 0.2)),
            answers: Some(Traffic::default()),
        };
        let w = ways(&known, Measure::Errors, &r);
        let flag = find(&w, "flag");
        assert!(find(&w, "flag_adjusted").days_needed < flag.days_needed);
        let diluted = find(&w, "flag_everyone").detectable.unwrap();
        assert!(diluted > flag.detectable.unwrap(), "{w:?}");
        assert!(find(&w, "answers").days_needed.is_none());
    }

    /// What the budget promises is what the comparison shows: after the
    /// days it gives, most planted changes of that size are seen.
    #[test]
    fn the_days_given_are_enough_to_see_the_change() {
        use crate::anytime::{Counts, difference};
        let r = ask(0.1, 28);
        let w = budget(traffic(60.0, 0.2), &r);
        let days = find(&w, "flag").days_needed.unwrap();
        let n = (days * 30) as u32;
        let mut rng = Rng::new(12);
        let mut side = |p| Counts::new(rng.binomial(n, p), f64::from(n));
        let runs = 400;
        let seen = (0..runs)
            .filter(|_| {
                let e = difference(side(0.2), side(0.3), 1.0).unwrap();
                e.p_value(r.effect) < r.false_alarm
            })
            .count();
        assert!(seen * 10 > runs * 6, "{seen} of {runs} in {days} days");
    }
}
