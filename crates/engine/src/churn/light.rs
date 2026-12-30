//! The part of the churn report that is about now (D-390): how many left,
//! when and after how long, who is quiet, who came back.
//!
//! One row per person comes from `person_day` for the closed days and from
//! the events of the others, with their active days as bits ([`ActiveDays`]).
//! Everything is counted here, person after person, so nothing is held for
//! each but the row being read.

use std::collections::{BTreeMap, HashMap};

use chrono::{DateTime, Datelike, Utc};
use openlens_featuremap::FeatureMap;
use openlens_query::{QueryEngine, Row, STORED_PERSON_DAY};

use super::*;
use crate::board_detail::role_of;
use crate::population::only_followed;
use crate::spans::{self, ActiveDays, MOST};
use crate::weeks::micros;
use crate::{Filters, Result, Span, board_people, source, tasks};

/// Days that the report reads.
const DAYS: i64 = 90;
/// Roles listed at most, the most users first.
const ROLES: usize = 12;
/// Seconds in a day.
const DAY: i64 = 86_400;

/// Until when a report counts.
#[derive(Debug, Clone, Copy)]
pub(super) struct At {
    /// Seconds between its end and now.
    end: i64,
    /// Its last day, in days since 1970 (UTC).
    today: i64,
}

impl At {
    /// Until `now`.
    pub(super) fn now(now: DateTime<Utc>) -> Self {
        Self {
            end: 0,
            today: spans::day_of(now),
        }
    }

    /// Until the end of the last day that is over (UTC).
    pub(super) fn midnight(now: DateTime<Utc>) -> Self {
        Self {
            end: now.timestamp().rem_euclid(DAY),
            today: spans::day_of(now) - 1,
        }
    }

    /// The `days` before the end.
    pub(super) fn span(self, days: i64) -> Span {
        Span {
            start: self.end + days * DAY,
            end: self.end,
        }
    }

    /// Its last day.
    pub(super) fn date(self) -> NaiveDate {
        NaiveDate::default() + Duration::days(self.today)
    }
}

/// People alike: the days before the last one of the report when they first
/// came and were last active, and whether they left.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
struct Alike {
    /// None for those who were there before the days read (D-275).
    came: Option<i64>,
    last: i64,
    gone: bool,
}

/// Those of a role who arrived.
#[derive(Debug)]
struct Role {
    /// How long they stayed and whether they left, and how many did.
    lives: BTreeMap<(i64, bool), i64>,
    /// The longest time that one of them was followed.
    followed: i64,
}

/// What the scan counts.
#[derive(Debug, Default)]
pub(super) struct People {
    alike: HashMap<Alike, i64>,
    at_start: i64,
    churned: i64,
    cancelled: i64,
    /// Per role, those who arrived.
    roles: HashMap<String, Role>,
    /// There are more than [`MOST`] roles: none is kept.
    too_many: bool,
    /// The days between two active days of someone, and how often.
    gaps: BTreeMap<i64, i64>,
    /// The quiet people listed: the longest without activity first.
    quiet: BTreeMap<(i64, String), Listed>,
    matched: i64,
}

/// Someone quiet.
#[derive(Debug)]
struct Listed {
    role: Option<String>,
    recent: i64,
    before: i64,
}

/// One person of the scan.
struct Person<'a> {
    id: &'a str,
    role: Option<&'a str>,
    /// Their active days, the latest first, as days before the last one of
    /// the report.
    days: &'a [i64],
    /// When they first came, in the same days, in any environment.
    first_seen: Option<i64>,
    cancelled: bool,
}

impl People {
    /// Count `p`, for the churn window `c`.
    fn add(&mut self, p: &Person<'_>, c: i64, quiet: Quiet) {
        let (Some(&last), Some(&seen)) = (p.days.first(), p.days.last()) else {
            return;
        };
        let gone = last > c || p.cancelled;
        let came = p.first_seen.map_or(seen, |f| f.max(seen));
        let came = (came <= WHOLE_DAYS).then_some(came);
        *self.alike.entry(Alike { came, last, gone }).or_default() += 1;
        self.cancelled += i64::from(p.cancelled);
        if seen > c && last <= 2 * c {
            self.at_start += 1;
            self.churned += i64::from(gone);
        }
        for (after, before) in p.days.iter().zip(p.days.iter().skip(1)) {
            *self.gaps.entry(before - after).or_default() += 1;
        }
        if let Some(came) = came {
            let days = followed(came - last, last, gone);
            self.role(p.role.unwrap_or("(none)"), (came - last, gone), days);
        }
        if !gone {
            self.quiet(p, last, c, quiet);
        }
    }

    fn role(&mut self, role: &str, life: (i64, bool), followed: i64) {
        if self.too_many {
            return;
        }
        if let Some(of) = self.roles.get_mut(role) {
            *of.lives.entry(life).or_default() += 1;
            of.followed = of.followed.max(followed);
        } else if self.roles.len() < MOST {
            let lives = BTreeMap::from([(life, 1)]);
            self.roles.insert(role.to_owned(), Role { lives, followed });
        } else {
            self.too_many = true;
            self.roles = HashMap::new();
        }
    }

    /// List `p`, last active `last` days ago, when they pass the limits.
    fn quiet(&mut self, p: &Person<'_>, last: i64, c: i64, limits: Quiet) {
        let within = |from: i64, to: i64| {
            let days = p.days.iter().filter(|d| (from..to).contains(*d));
            days.count() as i64
        };
        // The day of a clock that is ahead counts as the last one.
        let (recent, before) = (within(-1, c), within(c, 2 * c));
        let passes = limits.idle_days.is_none_or(|d| last >= d)
            && limits.min_drop.is_none_or(|d| before - recent >= d);
        if !passes {
            return;
        }
        self.matched += 1;
        let place = (-last, p.id);
        let full = self.quiet.len() >= MAX_QUIET;
        let after = |(last, id): &(i64, String)| (*last, id.as_str()) > place;
        if full && !self.quiet.last_key_value().is_some_and(|(k, _)| after(k)) {
            return;
        }
        let listed = Listed {
            role: p.role.map(str::to_owned),
            recent,
            before,
        };
        self.quiet.insert((-last, p.id.to_owned()), listed);
        if full {
            self.quiet.pop_last();
        }
    }

    /// The users who arrived in the days read, [`EARLY_DAYS`] ago or more,
    /// and of them those who left.
    pub(super) fn eligible(&self) -> (i64, i64) {
        let old = |a: &Alike| a.came.is_some_and(|came| came >= EARLY_DAYS);
        let of = self.alike.iter().filter(|(a, _)| old(a));
        of.fold((0, 0), |(all, gone), (a, n)| {
            (all + n, gone + if a.gone { *n } else { 0 })
        })
    }

    /// The report, `at` a day, without what [`super::people`] makes.
    fn told(self, at: At, window: i64) -> ChurnReport {
        let date = |ago: i64| at.date() - Duration::days(ago);
        let mut out = ChurnReport {
            window,
            active_at_start: self.at_start,
            churned_recent: self.churned,
            cancelled: self.cancelled,
            quiet_matched: self.matched,
            ..ChurnReport::default()
        };
        let mut lives: Vec<(i64, bool)> = Vec::new();
        let mut weeks: BTreeMap<String, i64> = BTreeMap::new();
        let mut leave: BTreeMap<i64, i64> = BTreeMap::new();
        for (Alike { came, last, gone }, n) in self.alike {
            out.users += n;
            if gone {
                let day = date(last);
                let monday = day - Duration::days(i64::from(day.weekday().num_days_from_monday()));
                *weeks.entry(monday.to_string()).or_default() += n;
            }
            let Some(came) = came else {
                continue;
            };
            let life = came - last;
            out.arrived += n;
            out.followed_days = out.followed_days.max(Some(followed(life, last, gone)));
            lives.extend(same(life, gone, n));
            if came <= window {
                out.new_recent += n;
            }
            if gone {
                *leave.entry((life / 7).min(12)).or_default() += n;
            }
        }
        out.by_week = weeks.into_iter().collect();
        out.leave_week = leave.into_iter().collect();
        out.survival = curve(&lives, out.followed_days);
        out.median_days = median_days(&lives);
        out.by_role = self
            .roles
            .into_iter()
            .map(|(role, of)| {
                let lives = of.lives.into_iter();
                let lives: Vec<_> = lives.flat_map(|((d, g), n)| same(d, g, n)).collect();
                let s30 = survival(&lives, &[30]).first().map(|x| x.1);
                (role, lives.len() as i64, s30.filter(|_| of.followed >= 30))
            })
            .collect();
        out.by_role
            .sort_by(|a, b| b.1.cmp(&a.1).then_with(|| a.0.cmp(&b.0)));
        out.by_role.truncate(ROLES);
        // Gaps between active days → a suggested window.
        out.suggested_from = self.gaps.values().sum();
        out.suggested = p90(&self.gaps).map(|p90| {
            let mut choices = [7, 14, 21, 30, 45, 60].into_iter();
            choices.find(|&days| days >= p90).unwrap_or(60)
        });
        out.quiet = self
            .quiet
            .into_iter()
            .map(|((last, distinct_id), x)| QuietUser {
                distinct_id,
                role: x.role,
                last_day: date(-last).to_string(),
                idle_days: -last,
                recent_days: x.recent,
                before_days: x.before,
            })
            .collect();
        out
    }
}

/// `n` users who lived `life` days, for [`survival`].
fn same(life: i64, gone: bool, n: i64) -> impl Iterator<Item = (i64, bool)> {
    std::iter::repeat_n((life, gone), usize::try_from(n).unwrap_or(0))
}

/// The 90th percentile of the values, given how many there are of each.
fn p90(counts: &BTreeMap<i64, i64>) -> Option<i64> {
    let n: i64 = counts.values().sum();
    let mut before = (n - 1) * 9 / 10;
    counts.iter().find_map(|(v, k)| {
        before -= k;
        (before < 0).then_some(*v)
    })
}

/// The people of `project` that `f` keeps, over 90 days, counted at `now`
/// until `at`, and of them the `quiet` ones.
pub(super) async fn people(
    q: &QueryEngine,
    project: &str,
    map: Option<&FeatureMap>,
    f: &Filters,
    (now, at): (DateTime<Utc>, At),
    quiet: Quiet,
) -> Result<People> {
    let c = map.map_or(14, |m| i64::from(m.churn_days()));
    let q = &q.with_params(&f.params()?);
    let sql = people_sql(q, project, map, f, (now, at)).await?;
    let first_bit = i64::from(at.end > 0);
    let add = move |people: &mut People, row: &Row<'_>| {
        if row.int(0) != Some(1) {
            return;
        }
        let Some(id) = row.text(1) else {
            return;
        };
        // The bit 1 is the last day. The bit 0, the day after it, is a clock
        // that is ahead, or today when the report stops before it.
        let on = ActiveDays::read(row, 5);
        let days: Vec<i64> = (first_bit..=DAYS + 1)
            .filter(|bit| on.has(*bit))
            .map(|bit| bit - 1)
            .collect();
        let person = Person {
            id,
            role: row.text(2),
            days: &days,
            first_seen: row.int(3).map(|t| at.today - t.div_euclid(DAY * 1_000_000)),
            cancelled: row.int(4) == Some(1),
        };
        people.add(&person, c, quiet);
    };
    Ok(q.fold(project, &sql, add).await?)
}

/// The query of [`people`]: one row per person, with whether they count,
/// their id and role, when they were first seen, whether they cancelled, and
/// their days as bits.
///
/// A closed day comes from `person_day` whatever the map it was rolled up
/// with (D-328): the map in force names the role here.
async fn people_sql(
    q: &QueryEngine,
    project: &str,
    map: Option<&FeatureMap>,
    f: &Filters,
    (now, at): (DateTime<Utc>, At),
) -> Result<String> {
    let all = spans::everyone(f);
    let (src, role) = (source(map), role_of(map));
    let daily = q.daily(project).await?;
    let followed = only_followed(daily, "distinct_id");
    let span = at.span(DAYS);
    let (rolled, _) = board_people::days_of_any_map(q, project, now, DAYS + 1).await?;
    let (skip, rolled) = board_people::split_span(&rolled, now, span, &all, &role);
    let words = spans::words_for(DAYS + 1);
    let each = |make: &dyn Fn(usize) -> String| {
        let columns: Vec<String> = (0..words).map(make).collect();
        columns.join(", ")
    };
    let names = each(&|i| format!("w{i}"));
    let marks = format!(
        "max(CASE WHEN t IS NOT NULL THEN role END) AS role, {}",
        spans::days_sql(at.today, words)
    );
    let w = all.clause_span(span, now)?;
    let mut rows = format!(
        "SELECT distinct_id, {marks}, 0 AS cancelled FROM \
         (SELECT distinct_id, role, max(CASE WHEN {INTERACTION} THEN {ts} END) AS t \
          FROM {src} WHERE {w}{skip}{followed} GROUP BY distinct_id, role, date) AS e \
         GROUP BY distinct_id",
        ts = micros("timestamp"),
    );
    if let Some(w) = rolled {
        rows.push_str(&format!(
            " UNION ALL SELECT person_of(person) AS distinct_id, role, {names}, 0 AS cancelled \
             FROM (SELECT person, {marks} FROM \
              (SELECT person, {role} AS role, {t} AS t FROM {STORED_PERSON_DAY} \
               WHERE {w}{followed}) AS r GROUP BY person) AS g",
            t = micros("last_interaction_ts"),
            followed = only_followed(daily, "person_of(person)"),
        ));
    }
    if let Some(event) = map.and_then(|m| m.churn_event.as_deref()) {
        // A narrow scan of the one event, whatever the day.
        rows.push_str(&format!(
            " UNION ALL SELECT DISTINCT distinct_id, CAST(NULL AS VARCHAR) AS role, {none}, \
             1 AS cancelled FROM {src} WHERE {w} AND event = {event}{followed}",
            none = each(&|i| format!("CAST(NULL AS BIGINT) AS w{i}")),
            event = crate::lit(event)?,
        ));
    }
    Ok(format!(
        "SELECT {counts} AS counts, u.distinct_id, u.role, {first} AS first_seen, \
           u.cancelled, {named} FROM persons p RIGHT JOIN \
         (SELECT distinct_id, max(role) AS role, {merged}, max(cancelled) AS cancelled \
          FROM ({rows}) AS d GROUP BY distinct_id) AS u ON p.person = u.distinct_id",
        counts = spans::counts(f, "distinct_id"),
        first = micros("p.first_seen"),
        named = each(&|i| format!("u.w{i}")),
        merged = each(&|i| format!("bit_or(w{i}) AS w{i}")),
    ))
}

/// The report of now, without the days (D-375) nor what [`super::people`]
/// makes.
pub(super) async fn report(
    q: &QueryEngine,
    project: &str,
    map: Option<&FeatureMap>,
    f: &Filters,
    quiet: Quiet,
) -> Result<ChurnReport> {
    let (now, c) = (Utc::now(), map.map_or(14, |m| i64::from(m.churn_days())));
    let at = At::now(now);
    let people = people(q, project, map, f, (now, at), quiet).await?;
    // Who came back is read as on the board.
    let away = tasks::days_for_returns(c);
    let (rolled, _) = board_people::days_of_any_map(q, project, now, away).await?;
    let src = source(map);
    let rows = board_people::People {
        src: &src,
        role: role_of(map),
        task: "FALSE",
        rolled,
        now,
    }
    .rows(&tasks::wherever(f), away)?;
    let resurrected = tasks::resurrected(q, project, &rows, f, c).await?;
    Ok(ChurnReport {
        resurrected,
        quiet_filter: quiet,
        ..people.told(at, c)
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_percentile_counts_every_value() {
        // 1 nine times, then 5: the ninth of ten is still 1.
        assert_eq!(p90(&BTreeMap::from([(1, 9), (5, 1)])), Some(1));
        assert_eq!(p90(&BTreeMap::from([(1, 8), (5, 2)])), Some(5));
        assert_eq!(p90(&BTreeMap::new()), None);
    }

    /// The list holds the longest without activity, in the order of the ids
    /// among equals, however they come, and counts them all.
    #[test]
    fn the_list_of_quiet_people_keeps_the_longest_quiet() {
        let mut people = People::default();
        for n in (0..300).rev() {
            let id = format!("u{n:03}");
            let days = [n / 30, 13];
            let person = Person {
                id: &id,
                role: None,
                days: &days,
                first_seen: None,
                cancelled: false,
            };
            people.add(&person, 14, Quiet::default());
        }
        let at = At {
            end: 0,
            today: 20_000,
        };
        let r = people.told(at, 14);
        assert_eq!((r.quiet.len(), r.quiet_matched), (MAX_QUIET, 300));
        let ids: Vec<_> = r.quiet.iter().map(|u| u.distinct_id.as_str()).collect();
        assert_eq!((ids[0], ids[29], ids[30]), ("u270", "u299", "u240"));
        assert_eq!((ids[90], ids[99]), ("u180", "u189"));
        assert_eq!(r.quiet[0].idle_days, 9);
        assert_eq!(r.quiet[0].recent_days, 2);
    }
}
