//! `evidence.compare` (#1095, D-243): two shares, the range that holds
//! their true difference at whatever moment it is read, and the evidence
//! so far, look by look. Before a release and since it, two periods, or
//! the sessions with a flag against the others. Never a verdict (D-200).

use chrono::{Duration, NaiveDate};
use serde::Serialize;

use super::budget::{BEFORE, before_sums, people};
use super::{
    DayCount, Days, MAX_DAYS, OLDEST_DAYS, SUMS, Scope, day_of, ending, per_day, sums, today, units,
};
use crate::adjust::{Before, learn};
use crate::anytime::{Counts, Estimate, difference};
use crate::clusters::{Sums, spread};
use crate::{EngineError, Result, int};

/// The days before a release or a period it is compared with when the
/// caller names none: four whole weeks, so every weekday weighs the same.
pub const BASE_DAYS: i64 = 28;
/// How far back a release's first day is looked for.
const RELEASE_DAYS: i64 = 180;

/// What is compared.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Basis {
    /// The sessions of a release against those of the days before it.
    Release(String),
    /// The sessions with a flag on against the others, over the same days.
    Flag(String),
    /// A period against an earlier one.
    Periods,
}

impl Basis {
    fn key(&self) -> &'static str {
        match self {
            Self::Release(_) => "release",
            Self::Flag(_) => "flag",
            Self::Periods => "periods",
        }
    }

    fn of(&self) -> Option<String> {
        match self {
            Self::Release(x) | Self::Flag(x) => Some(x.clone()),
            Self::Periods => None,
        }
    }
}

/// What the caller asks.
#[derive(Debug, Clone)]
pub struct Request {
    /// What is compared.
    pub basis: Basis,
    /// First day of the second side.
    pub from: Option<NaiveDate>,
    /// Its last day.
    pub to: Option<NaiveDate>,
    /// First day of the side compared with.
    pub base_from: Option<NaiveDate>,
    /// Its last day.
    pub base_to: Option<NaiveDate>,
    /// The size of change the caller cares about, as a share.
    pub effect: f64,
    /// The rate of false alarms the caller accepts.
    pub false_alarm: f64,
}

/// The days of both sides: the earlier side and the later one, the same
/// days for a flag. `first` is the release's first day. Refuses, with why
/// (pure).
///
/// # Errors
/// Why the days asked for cannot be compared.
pub fn windows(
    r: &Request,
    first: Option<NaiveDate>,
    today: NaiveDate,
) -> std::result::Result<(Days, Days), &'static str> {
    let from = r
        .from
        .max(first)
        .ok_or("give `from`, the first day of the change: it stays the same at every look")?;
    let last = from + Duration::days(MAX_DAYS - 1);
    let to = r.to.unwrap_or_else(|| today.min(last));
    let after = Days { from, to };
    if from > to || to > today {
        return Err("`from` must not be after `to`, nor `to` after today");
    }
    if after.count() > MAX_DAYS {
        return Err("a side holds 90 days at most");
    }
    let before = if let Basis::Flag(_) = r.basis {
        if r.base_from.is_some() || r.base_to.is_some() {
            return Err("a flag compares two groups over the same days: leave the base days out");
        }
        after
    } else {
        // The day a release came out holds sessions of both: left out.
        let edge = first.unwrap_or(from).min(from);
        let base_to = r.base_to.unwrap_or(edge - Duration::days(1));
        let base = match r.base_from {
            Some(d) => Days {
                from: d,
                to: base_to,
            },
            None => ending(base_to, BASE_DAYS),
        };
        if base.from > base.to || base.to >= from {
            return Err("the base days must end before `from`, and start before they end");
        }
        if base.count() > MAX_DAYS {
            return Err("a side holds 90 days at most");
        }
        base
    };
    if before.from < today - Duration::days(OLDEST_DAYS) {
        return Err("the days asked for are older than the events kept");
    }
    Ok((before, after))
}

/// One side of the comparison.
#[derive(Debug, Clone, Serialize)]
pub struct Side {
    /// Its days.
    #[serde(flatten)]
    pub days: Days,
    /// People behind it.
    pub people: i64,
    /// Units: sessions, tasks, measurements or answers.
    pub of: i64,
    /// Units that had it.
    pub count: i64,
    /// The share; none without a unit.
    pub rate: Option<f64>,
}

impl Side {
    pub(crate) fn new(days: Days, s: &Sums) -> Self {
        Self {
            days,
            people: s.people as i64,
            of: s.n as i64,
            count: s.k as i64,
            rate: s.counts().rate(),
        }
    }
}

/// The difference as read at the end of one day.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct Look {
    /// The day.
    pub day: NaiveDate,
    /// The later side minus the earlier one.
    pub difference: f64,
    /// The lowest true difference the data allow.
    pub low: f64,
    /// The highest.
    pub high: f64,
    /// Units of the later side so far.
    pub of: i64,
}

/// How the range stands against the size the caller cares about.
#[derive(Debug, Clone, Copy, PartialEq, Serialize)]
pub struct Size {
    /// That size.
    pub effect: f64,
    /// The whole range is smaller than it, both ways.
    pub range_inside: bool,
    /// The whole range is larger than it, one way.
    pub range_beyond: bool,
}

/// The difference and what the data allow to say about it.
#[derive(Debug, Clone, Serialize)]
pub struct Read {
    /// The later side minus the earlier one (with the flag minus without).
    pub difference: f64,
    /// The lowest true difference the data allow, at any look.
    pub low: f64,
    /// The highest.
    pub high: f64,
    /// Zero is outside the range.
    pub excludes_zero: bool,
    /// How many times better the data fit a difference than none.
    pub evidence: f64,
    /// The always-valid p-value.
    pub p_value: f64,
    /// Against the size the caller cares about.
    pub size: Size,
}

impl Read {
    pub(crate) fn new(e: &Estimate, effect: f64, false_alarm: f64) -> Self {
        let (low, high) = e.range(effect, false_alarm);
        Self {
            difference: e.difference,
            low,
            high,
            excludes_zero: low > 0.0 || high < 0.0,
            evidence: e.evidence(effect),
            p_value: e.p_value(effect),
            size: Size {
                effect,
                range_inside: low > -effect && high < effect,
                range_beyond: low > effect || high < -effect,
            },
        }
    }
}

/// The difference with each person's earlier behaviour taken out (CUPED,
/// #1100, D-245), for a flag.
#[derive(Debug, Clone, Serialize)]
pub struct Adjusted {
    /// The days before the flag that were read.
    pub days_before: Days,
    /// People of both sides seen in those days.
    pub people_before: i64,
    /// The share of the variance those days explain.
    pub explained: f64,
    /// The difference; none when it could not be adjusted.
    pub read: Option<Read>,
    /// Why not.
    pub why: Option<&'static str>,
}

/// Adjust the difference `e` of a flag's `sides` (pure). `marked`: the flag
/// was already on in the days before, which then hold its effect.
#[must_use]
pub fn adjusted(
    e: Option<&Estimate>,
    sides: &[(Sums, Before); 2],
    days_before: Days,
    marked: bool,
    r: &Request,
) -> Adjusted {
    let learnt = learn(sides).filter(|_| !marked);
    let read = learnt
        .zip(e)
        .map(|(a, e)| Read::new(&a.apply(e, sides), r.effect, r.false_alarm));
    let people = sides[0].1.people + sides[1].1.people;
    Adjusted {
        days_before,
        people_before: people as i64,
        explained: learnt.map_or(0.0, |a| a.explained),
        why: match read {
            Some(_) => None,
            None if marked => Some(
                "the flag was already on in the days before `from`: give its first day as `from`",
            ),
            None if people < 1.0 => Some("nobody compared was seen in the days before `from`"),
            None => Some("the days before say nothing about what people do now"),
        },
        read,
    }
}

/// The comparison.
#[derive(Debug, Clone, Serialize)]
pub struct Comparison {
    /// Project id.
    pub project: String,
    /// Environment.
    pub environment: String,
    /// The measure's key.
    pub measure: &'static str,
    /// What it counts, in words.
    pub label: &'static str,
    /// Whether a higher share is better.
    pub higher_is_better: bool,
    /// The feature, when asked.
    pub feature: Option<String>,
    /// `release`, `flag` or `periods`.
    pub basis: &'static str,
    /// The release or the flag.
    pub name: Option<String>,
    /// The rate of false alarms accepted.
    pub false_alarm: f64,
    /// The earlier days, or the sessions without the flag.
    pub before: Side,
    /// The later days, or the sessions with the flag.
    pub after: Side,
    /// How many times more the shares vary than independent sessions
    /// would, because the same people come back.
    pub spread: f64,
    /// The difference; none while a side is empty.
    pub read: Option<Read>,
    /// For a flag, the difference less what people already did before.
    pub adjusted: Option<Adjusted>,
    /// The first day whose range excluded zero.
    pub first_excluded: Option<NaiveDate>,
    /// The difference at the end of each day, oldest first.
    pub looks: Vec<Look>,
}

/// The difference at the end of each day of `after`, from the counts per
/// day (pure). The days of the earlier side before `after` count whole.
#[must_use]
pub fn looks(days: &[DayCount], after: Days, spread: f64, r: &Request) -> Vec<Look> {
    let (mut sides, mut out) = ([Counts::default(); 2], Vec::new());
    let mut rows = days.iter().peekable();
    let mut day = after.from;
    while day <= after.to {
        let mut moved = false;
        while let Some(x) = rows.next_if(|x| x.day <= day) {
            if let Some(s) = sides.get_mut(x.side) {
                s.k += x.k;
                s.n += x.n;
            }
            moved |= x.day == day;
        }
        if moved && let Some(e) = difference(sides[0], sides[1], spread) {
            let (low, high) = e.range(r.effect, r.false_alarm);
            out.push(Look {
                day,
                difference: e.difference,
                low,
                high,
                of: sides[1].n as i64,
            });
        }
        day += Duration::days(1);
    }
    out
}

/// The first local day release `name` was seen.
async fn first_day(s: &Scope<'_>, name: &str) -> Result<Option<NaiveDate>> {
    let mut p = s.f.params()?;
    let bound = crate::bind(&mut p, name)?;
    let sql = format!(
        "SELECT min({}) AS d FROM events WHERE {} AND release = {bound}",
        s.f.day()?,
        s.f.clause(RELEASE_DAYS)?
    );
    let rows = s.q.with_params(&p).sql(s.project, &sql).await?.rows;
    Ok(rows.first().and_then(|r| day_of(r, "d")))
}

/// Read the comparison `r` of the scope `s`: two queries, three for a
/// release.
///
/// # Errors
/// When the days, the release or the flag cannot be compared, or the
/// events cannot be read.
pub async fn read(s: &Scope<'_>, r: &Request) -> Result<Comparison> {
    let bad = EngineError::InvalidFilter;
    let mut p = s.f.params()?;
    let (mut first, mut skip, mut mark) = (None, None, "false".to_owned());
    match &r.basis {
        Basis::Release(name) => {
            let seen = first_day(s, name).await?;
            first = Some(seen.ok_or(bad("no session of this release in the last 180 days"))?);
            mark = format!("release = {}", crate::bind(&mut p, name)?);
        }
        Basis::Flag(key) => {
            if !crate::insights::valid_flag(key) {
                return Err(bad("a flag key is lowercase letters, digits, - and _"));
            }
            skip = crate::subtraction::retired_by(key);
            // Only [a-z0-9_-] passed: safe inside the literal.
            mark = format!("strpos(concat(',', coalesce(flags, ''), ','), ',{key},') > 0");
        }
        Basis::Periods => {}
    }
    let (before, after) = windows(r, first, today(s.f)).map_err(bad)?;
    let side = match &r.basis {
        Basis::Release(_) => format!(
            "CASE WHEN mark = 1 AND {} THEN 1 WHEN mark = 0 AND {} THEN 0 END",
            after.holds("d"),
            before.holds("d")
        ),
        Basis::Flag(_) => format!("CASE WHEN {} THEN mark END", after.holds("d")),
        Basis::Periods => format!(
            "CASE WHEN {} THEN 1 WHEN {} THEN 0 END",
            after.holds("d"),
            before.holds("d")
        ),
    };
    // The four weeks before a flag tell how its people already behaved.
    let earlier = ending(before.from - Duration::days(1), BASE_DAYS);
    let flag = matches!(r.basis, Basis::Flag(_));
    let start = if flag { earlier.from } else { before.from };
    let units = units(s, start, &mark, skip)?;
    let q = s.q.with_params(&p);
    let totals = if flag {
        format!(
            "WITH u AS ({units}) SELECT side, {SUMS}, {BEFORE}, max(m0) AS marked \
             FROM ({}) x GROUP BY side",
            people(&side, &after.holds("d"), &earlier)
        )
    } else {
        format!(
            "SELECT side, {SUMS} FROM (SELECT side, uid, sum(k) AS k, sum(n) AS n FROM \
             (SELECT {side} AS side, uid, k, n FROM ({units}) u) s \
             WHERE side IS NOT NULL GROUP BY side, uid) x GROUP BY side"
        )
    };
    let (totals, days) = futures::try_join!(
        async { q.sql(s.project, &totals).await.map_err(EngineError::from) },
        per_day(&q, s.project, &units, &side)
    )?;
    let (mut sides, mut earlier_sides) = ([Sums::default(); 2], [Before::default(); 2]);
    let mut marked = false;
    for row in &totals.rows {
        let i = usize::from(int(row, "side") == 1);
        sides[i] = sums(row);
        if flag {
            earlier_sides[i] = before_sums(row);
            marked |= int(row, "marked") > 0;
        }
    }
    let spread = spread(&sides);
    let estimate = difference(sides[0].counts(), sides[1].counts(), spread);
    let both = [(sides[0], earlier_sides[0]), (sides[1], earlier_sides[1])];
    let looks = looks(&days, after, spread, r);
    Ok(Comparison {
        project: s.project.to_owned(),
        environment: s.f.environment.clone(),
        measure: s.measure.key(),
        label: s.measure.label(),
        higher_is_better: s.measure.up(),
        feature: s.feature.map(str::to_owned),
        basis: r.basis.key(),
        name: r.basis.of(),
        false_alarm: r.false_alarm,
        before: Side::new(before, &sides[0]),
        after: Side::new(after, &sides[1]),
        spread,
        read: estimate.map(|e| Read::new(&e, r.effect, r.false_alarm)),
        adjusted: flag.then(|| adjusted(estimate.as_ref(), &both, earlier, marked, r)),
        first_excluded: looks
            .iter()
            .find(|l| l.low > 0.0 || l.high < 0.0)
            .map(|l| l.day),
        looks,
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::anytime::{DEFAULT_EFFECT, DEFAULT_FALSE_ALARM};

    fn d(s: &str) -> NaiveDate {
        s.parse().unwrap()
    }

    fn ask(basis: Basis) -> Request {
        Request {
            basis,
            from: None,
            to: None,
            base_from: None,
            base_to: None,
            effect: DEFAULT_EFFECT,
            false_alarm: DEFAULT_FALSE_ALARM,
        }
    }

    #[test]
    fn the_start_is_fixed_and_the_sides_never_overlap() {
        let now = d("2026-12-28");
        let release = ask(Basis::Release("v2".into()));
        let (b, a) = windows(&release, Some(d("2026-12-20")), now).unwrap();
        assert_eq!((a.from, a.to), (d("2026-12-20"), now));
        assert_eq!((b.to, b.count()), (d("2026-12-19"), BASE_DAYS));
        // A later part of the release is still compared with the days
        // before the release, not with its own first days.
        let late = Request {
            from: Some(d("2026-12-25")),
            ..release.clone()
        };
        let (b2, a2) = windows(&late, Some(d("2026-12-20")), now).unwrap();
        assert_eq!((b2, a2.from), (b, d("2026-12-25")));
        // An old release stops after 90 days.
        let (_, old) = windows(&release, Some(d("2026-08-01")), now).unwrap();
        assert_eq!(old.count(), MAX_DAYS);

        let flag = ask(Basis::Flag("new-nav".into()));
        assert!(windows(&flag, None, now).is_err(), "a flag needs a start");
        let flag = Request {
            from: Some(d("2026-12-01")),
            ..flag
        };
        let (b, a) = windows(&flag, None, now).unwrap();
        assert_eq!(b, a);
        let both = Request {
            base_to: Some(d("2026-11-01")),
            ..flag
        };
        assert!(windows(&both, None, now).is_err());

        let periods = Request {
            from: Some(d("2026-12-10")),
            to: Some(d("2026-12-20")),
            base_to: Some(d("2026-12-10")),
            ..ask(Basis::Periods)
        };
        assert!(windows(&periods, None, now).is_err(), "they overlap");
        let future = Request {
            to: Some(d("2027-01-02")),
            base_to: None,
            ..periods
        };
        assert!(windows(&future, None, now).is_err());
    }

    #[test]
    fn each_look_adds_its_day_and_the_last_one_holds_everything() {
        let row = |side, day: &str, k, n| DayCount {
            side,
            day: d(day),
            k,
            n,
        };
        let days = [
            row(0, "2026-12-01", 10.0, 100.0),
            row(0, "2026-12-02", 10.0, 100.0),
            row(1, "2026-12-03", 5.0, 20.0),
            row(1, "2026-12-05", 15.0, 60.0),
        ];
        let after = Days {
            from: d("2026-12-03"),
            to: d("2026-12-06"),
        };
        let l = looks(&days, after, 1.0, &ask(Basis::Periods));
        // A day without data is no look.
        let at: Vec<NaiveDate> = l.iter().map(|x| x.day).collect();
        assert_eq!(at, [d("2026-12-03"), d("2026-12-05")]);
        assert_eq!((l[0].of, l[1].of), (20, 80));
        assert!((l[1].difference - 0.15).abs() < 1e-9, "{l:?}");
        assert!(l[1].high - l[1].low < l[0].high - l[0].low, "{l:?}");
    }
}
