//! What People › Retention counts, read in two scans of the days (D-328):
//! one row per person, and one per person and feature, with their days as
//! bits. Each block of the page takes its counts from there, so a large
//! app's 90 days of people are not grouped again for every one of them.

use std::collections::{BTreeMap, HashMap};
use std::sync::Arc;
use std::time::Duration;

use chrono::{DateTime, NaiveDate, Utc};
use openlens_featuremap::FeatureMap;
use openlens_query::{Daily, QueryEngine, Row, STORED_PERSON_DAY};

use crate::board_detail::role_of;
use crate::person_days::PersonDays;
use crate::population::only_followed;
use crate::rhythm::{self, CADENCES, Cadence, DAYS, Interval};
use crate::use_shape::{Change, count_changes, days_read};
use crate::weeks::{Cohorts, Mondays, micros};
use crate::{EngineError, Filters, INTERACTION, Result, RetentionRow, board_people, source};

/// Days that the scan of the people reads: those the growth of a weekly app
/// needs ([`days_read`]). The period of an app is only known once its days
/// are read, and one scan serves both.
pub(crate) const BACK: i64 = 169;

/// For how long the counts are given again: the blocks of the page share
/// them. A number less than a minute old needs no date (D-266).
const SHARED: Duration = Duration::from_secs(60);

/// Features, or roles, counted at most. A protection (rule 17): an app that
/// sends an id as a feature has as many as it has ids, and each takes about
/// a kilobyte. Over it, none is listed.
pub(crate) const MOST: usize = 50_000;

/// Microseconds in a day.
const DAY: i64 = 86_400_000_000;
/// Days in one number, whose sign is left alone.
const WORD: i64 = 60;
/// Numbers for the days of one person: 300 days, and a monthly app reads 253.
const WORDS: usize = 5;

/// The UTC days on which someone used something, as bits. Bit 0 is tomorrow,
/// where a clock an hour ahead can put an event, 1 is today, 2 yesterday.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub(crate) struct ActiveDays([u64; WORDS]);

impl ActiveDays {
    /// From the numbers of a row, the first one in the column `first`.
    pub(crate) fn read(row: &Row<'_>, first: usize) -> Self {
        let mut out = Self::default();
        for (i, word) in out.0.iter_mut().enumerate() {
            let bits = row.int(first + i).unwrap_or(0);
            *word = u64::try_from(bits).unwrap_or(0);
        }
        out
    }

    /// Whether the day of the bit `i` is one of them.
    pub(crate) fn has(&self, i: i64) -> bool {
        let word = usize::try_from(i / WORD).ok().and_then(|w| self.0.get(w));
        word.is_some_and(|w| (w >> (i % WORD)) & 1 == 1)
    }

    /// Those of the last [`DAYS`] days. The first of these days is cut at
    /// the clock's time: `cut` says whether something happened after it.
    fn recent(&self, cut: bool) -> u128 {
        let [near, far, ..] = self.0;
        let all = u128::from(near) | (u128::from(far) << WORD);
        let first = 1_u128 << (DAYS + 1);
        (all & (first - 1)) | if cut { first } else { 0 }
    }
}

/// The length of the three curves of [`Use`], one after the other.
const CURVES: usize = 7 + 28 + 84;

/// Where the curve of each period is in [`Use::curve`], and its length.
fn place(period: Cadence) -> (usize, usize) {
    match period {
        Cadence::Daily => (0, 7),
        Cadence::Weekly => (7, 28),
        Cadence::Monthly => (35, 84),
    }
}

/// How the people of one thing use it: the app, a role or a feature.
#[derive(Debug, Clone, Default)]
pub(crate) struct Use {
    /// People who used it in the last [`DAYS`] days.
    people: i64,
    /// Those with an interval: the days between their first use and their
    /// last, and how many times they came back.
    intervals: HashMap<(u32, u32), i64>,
    /// People active on 1, 2 … N whole days of the last period, for each of
    /// the three periods ([`place`]).
    curve: Vec<i64>,
}

impl Use {
    /// Count someone who used it on `days`, bits as in [`ActiveDays`].
    fn add(&mut self, days: u128) {
        if days == 0 {
            return;
        }
        self.people += 1;
        let active = days.count_ones();
        if i64::from(active) >= rhythm::MIN_ACTIVE_DAYS {
            let between = days.ilog2() - days.trailing_zeros();
            *self.intervals.entry((between, active - 1)).or_default() += 1;
        }
        // From yesterday back: today is not a whole day.
        let whole = days >> 2;
        for period in CADENCES {
            let (start, length) = place(period);
            let on = (whole & ((1_u128 << length) - 1)).count_ones() as usize;
            if on > 0 {
                self.curve.resize(CURVES, 0);
                if let Some(n) = self.curve.get_mut(start + on - 1) {
                    *n += 1;
                }
            }
        }
    }

    /// How often they come back.
    pub(crate) fn interval(&self) -> Interval {
        let gaps = self.intervals.iter();
        let gaps = gaps.map(|((between, times), n)| (f64::from(*between) / f64::from(*times), *n));
        Interval::of(self.people, gaps.collect())
    }

    /// How many were active on 1, 2 … N days of the last `period`.
    pub(crate) fn active_days(&self, period: Cadence) -> Vec<i64> {
        let (start, length) = place(period);
        let curve = self.curve.get(start..start + length);
        curve.map_or_else(|| vec![0; length], <[i64]>::to_vec)
    }
}

/// The use of each role, or of each feature.
#[derive(Debug, Default)]
pub(crate) struct Groups {
    of: HashMap<String, Use>,
    /// There are more than [`MOST`]: none is kept.
    pub(crate) too_many: bool,
}

impl Groups {
    fn add(&mut self, key: &str, days: u128) {
        if days == 0 || self.too_many {
            return;
        }
        if let Some(of) = self.of.get_mut(key) {
            of.add(days);
        } else if self.of.len() < MOST {
            self.of.entry(key.to_owned()).or_default().add(days);
        } else {
            *self = Self {
                of: HashMap::new(),
                too_many: true,
            };
        }
    }

    /// Each key with its use, in no order.
    pub(crate) fn iter(&self) -> impl Iterator<Item = (&String, &Use)> {
        self.of.iter()
    }
}

/// How long someone has stayed, as [`crate::churn::stay`] reads it.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub(crate) struct Life {
    /// Days from their first visit ever to their last interaction.
    pub days: i64,
    /// Days since that interaction.
    pub since: i64,
    /// They sent the map's `churn_event`.
    pub cancelled: bool,
}

/// The counts of the scan of the people.
#[derive(Debug, Default)]
pub(crate) struct People {
    /// The day the counts were made, in days since 1970 (UTC).
    pub today: i64,
    /// The weekly retention cohorts, the oldest first.
    pub cohorts: Vec<RetentionRow>,
    /// The users first seen in the last 90 days.
    pub lives: BTreeMap<Life, usize>,
    /// How everyone uses the app.
    pub all: Use,
    /// The same per role.
    pub roles: Groups,
    /// Who was active in each period, the last one first, for the periods
    /// that the days read cover.
    pub changes: HashMap<Cadence, Vec<Change>>,
    /// Closed days, the oldest first, whose tables say who was there and not
    /// who did something, and whose events are gone: they are in the cohorts
    /// and in no other number here.
    uncounted: Vec<NaiveDate>,
    /// What `cohorts` is made from.
    weeks: Cohorts,
}

/// The counts of the scan of the features.
#[derive(Debug, Default)]
pub(crate) struct Features {
    /// How each is used.
    pub of: Groups,
    /// Closed days that could not be counted (D-070).
    pub unavailable: Vec<String>,
}

/// What `now` counts, or the same counted less than a minute ago ([`SHARED`])
/// for the same `key`. Only the server keeps it.
async fn shared<T: Send + Sync + 'static>(
    q: &QueryEngine,
    project: &str,
    what: &'static str,
    key: String,
    now: impl Future<Output = Result<T>>,
) -> Result<Arc<T>> {
    let now = Box::pin(async { now.await.map(Arc::new) });
    if !q.keeps_long() {
        return now.await;
    }
    // The first person identified changes who is a user (D-191).
    let anyone = crate::any_person(q, project).await?;
    let key = format!("{key} {anyone}");
    let kept = q.kept().get(project, what, key, |_| SHARED, now);
    Ok(kept.await?.value)
}

/// What of `f` changes who is counted.
fn who(f: &Filters) -> String {
    format!(
        "{:?} {:?} {:?} {} {}",
        f.environment, f.role, f.release, f.internal, f.tz
    )
}

/// The people of `project` that `f` keeps, over the last `back` days
/// ([`BACK`], or more for a longer period).
///
/// A closed day comes from `person_day`, whatever the map it was rolled up
/// with: it has nothing to do with what an interaction is, and the map in
/// force names the role here.
pub(crate) async fn people(
    q: &QueryEngine,
    project: &str,
    map: Option<&FeatureMap>,
    f: &Filters,
    back: i64,
) -> Result<Arc<People>> {
    let cancel = map.and_then(|m| m.churn_event.as_deref());
    // The name of the role's function says which rules it applies.
    let key = format!("{} {} {cancel:?} {back}", who(f), role_of(map));
    let now = async {
        let q = &q.with_params(&f.params()?);
        let now = Utc::now();
        let mondays = Mondays::at(f, now)?;
        let (rolled, uncounted) = board_people::days_of_any_map(q, project, now, back).await?;
        let sql = people_sql(q, project, map, f, (now, back), &mondays, &rolled).await?;
        let today = day_of(now);
        let mut p: People = q
            .fold(project, &sql, move |p: &mut People, row| {
                p.add(row, today, back, &mondays);
            })
            .await?;
        p.today = today;
        p.uncounted = uncounted;
        p.cohorts = p.weeks.rows(&mondays);
        Ok::<_, EngineError>(p)
    };
    shared(q, project, "people", key, now).await
}

/// How `project` uses its features over the last [`DAYS`] days, for the
/// people `f` keeps. A closed day comes from `person_day` when it was rolled
/// up with the `map` in force, which names the features.
pub(crate) async fn features(
    q: &QueryEngine,
    project: &str,
    map: Option<(&FeatureMap, i64)>,
    f: &Filters,
) -> Result<Arc<Features>> {
    let key = format!("{} {:?}", who(f), map.map(|(_, v)| v));
    let now = async {
        let q = &q.with_params(&f.params()?);
        let now = Utc::now();
        let days = PersonDays::open(q, project, map, now, DAYS).await?;
        let daily = q.daily(project).await?;
        let sql = features_sql(&days.uses(&everyone(f), DAYS)?, f, day_of(now), daily);
        let of: Groups = q
            .fold(project, &sql, |of: &mut Groups, row| {
                if row.int(1) == Some(1)
                    && let Some(key) = row.text(0)
                {
                    // The rows start at the clock's time, 90 days ago.
                    let days = ActiveDays::read(row, 2);
                    of.add(key, days.recent(days.has(DAYS + 1)));
                }
            })
            .await?;
        Ok::<_, EngineError>(Features {
            of,
            unavailable: days.unavailable,
        })
    };
    shared(q, project, "features", key, now).await
}

/// The day of `now`, in days since 1970 (UTC).
pub(crate) fn day_of(now: DateTime<Utc>) -> i64 {
    now.timestamp().div_euclid(86_400)
}

/// `f` with the team, which the scans leave out once people are grouped.
pub(crate) fn everyone(f: &Filters) -> Filters {
    Filters {
        internal: true,
        ..f.clone()
    }
}

/// Whether the grouped `id` counts for `f`, as 1 or 0: these numbers
/// follow people from one day to the next (D-322). A column, not a condition. `DataFusion` tests a condition on the key of a group before
/// it groups, so on each of its rows.
pub(crate) fn counts(f: &Filters, id: &str) -> String {
    let team = if f.internal {
        String::new()
    } else {
        format!(" AND NOT is_internal({id})")
    };
    format!("CASE WHEN is_followed({id}){team} THEN 1 ELSE 0 END")
}

/// The bit of [`ActiveDays`] of the time `t` (µs), `today` being a day since
/// 1970.
fn bit_sql(today: i64) -> String {
    format!("({} - t / {DAY})", today + 1)
}

/// The columns `w0`, `w1` … of [`ActiveDays`] over the times `t` (µs) of a
/// group, for `words` numbers of days.
pub(crate) fn days_sql(today: i64, words: usize) -> String {
    let bit = bit_sql(today);
    let word = |(i, from): (usize, i64)| {
        let to = from + WORD;
        format!(
            "bit_or(CASE WHEN {bit} >= {from} AND {bit} < {to} THEN 1 << ({bit} - {from}) END) AS w{i}"
        )
    };
    let words: Vec<String> = (0..)
        .step_by(60)
        .enumerate()
        .take(words)
        .map(word)
        .collect();
    words.join(", ")
}

/// The numbers that hold the last `back` days, tomorrow and today included.
pub(crate) fn words_for(back: i64) -> usize {
    usize::try_from((back + 1) / WORD + 1).map_or(WORDS, |w| w.min(WORDS))
}

/// The query of [`features`] over `uses` ([`PersonDays::uses`]): the feature,
/// whether the person counts, and their days.
fn features_sql(uses: &str, f: &Filters, today: i64, daily: Daily) -> String {
    let words = words_for(DAYS);
    let names: Vec<String> = (0..words).map(|i| format!("w{i}")).collect();
    format!(
        "SELECT feature, {counts} AS counts, {names} FROM \
         (SELECT distinct_id, feature, {days} FROM ({uses}) AS d \
          WHERE TRUE{followed} GROUP BY distinct_id, feature) AS u",
        counts = counts(f, "distinct_id"),
        names = names.join(", "),
        days = days_sql(today, words),
        followed = only_followed(daily, "distinct_id"),
    )
}

/// The query of [`people`]: one row per person, then one per person and role
/// (`k` is `=` and the role, or empty without one).
///
/// The days read from `person_day` (`rolled`) are grouped by the id and the
/// role as they were stored. Who the person is and what the role is called are then
/// asked once per group.
async fn people_sql(
    q: &QueryEngine,
    project: &str,
    map: Option<&FeatureMap>,
    f: &Filters,
    (now, back): (DateTime<Utc>, i64),
    mondays: &Mondays,
    rolled: &[NaiveDate],
) -> Result<String> {
    let (src, role) = (source(map), role_of(map));
    let all = everyone(f);
    let daily = q.daily(project).await?;
    let followed = only_followed(daily, "distinct_id");
    let (skip, rolled) = board_people::split(rolled, now, back, &all, &role);
    let today = day_of(now);
    let words = words_for(back);
    let names: Vec<String> = (0..words).map(|i| format!("w{i}")).collect();
    let each = |make: &dyn Fn(&str) -> String| {
        let columns: Vec<String> = names.iter().map(|n| make(n)).collect();
        columns.join(", ")
    };
    // A row says of a day when its first event was (`a`), its last one (`b`)
    // and its last interaction (`t`). What matters of the day 90 days ago is
    // whether something came after the clock's time, and the last one tells.
    let cut = (now - chrono::Duration::days(DAYS)).timestamp_micros();
    let marks = format!(
        "{days}, \
         bit_or(CASE WHEN b >= {cut} THEN (1 << {first}) | (1 << {last}) END) AS weeks, \
         max(CASE WHEN t >= {cut} AND {bit} = {oldest} THEN 1 END) AS cut",
        days = days_sql(today, words),
        first = mondays.week_sql("a"),
        last = mondays.week_sql("b"),
        bit = bit_sql(today),
        oldest = DAYS + 1,
    );
    let mut rows = format!(
        "SELECT distinct_id, role, {marks}, 0 AS cancelled FROM \
         (SELECT distinct_id, role, {ts} AS a, {ts} AS b, \
          CASE WHEN {INTERACTION} THEN {ts} END AS t \
          FROM {src} WHERE {w}{skip}{followed}) AS e GROUP BY distinct_id, role",
        ts = micros("timestamp"),
        w = all.clause_at(back, now)?,
    );
    if let Some(w) = rolled {
        rows.push_str(&format!(
            " UNION ALL SELECT person_of(person) AS distinct_id, {role} AS role, {names}, \
             weeks, cut, 0 AS cancelled FROM \
             (SELECT person, role, {marks} FROM \
              (SELECT person, role, {a} AS a, {b} AS b, {t} AS t \
               FROM {STORED_PERSON_DAY} WHERE {w}{followed}) AS r GROUP BY person, role) AS g",
            followed = only_followed(daily, "person_of(person)"),
            names = names.join(", "),
            a = micros("first_ts"),
            b = micros("last_ts"),
            t = micros("last_interaction_ts"),
        ));
    }
    if let Some(event) = map.and_then(|m| m.churn_event.as_deref()) {
        // A narrow scan of the one event, whatever the day.
        rows.push_str(&format!(
            " UNION ALL SELECT distinct_id, role, {none}, CAST(NULL AS BIGINT) AS weeks, \
             CAST(NULL AS BIGINT) AS cut, 1 AS cancelled FROM {src} \
             WHERE {w} AND event = {event}{followed}",
            none = each(&|n| format!("CAST(NULL AS BIGINT) AS {n}")),
            w = all.clause_at(DAYS, now)?,
            event = crate::lit(event)?,
        ));
    }
    Ok(format!(
        "WITH d AS ({rows}), \
         u AS (SELECT distinct_id, k, {merged}, bit_or(weeks) AS weeks, max(cut) AS cut, \
                 max(cancelled) AS cancelled FROM \
               (SELECT distinct_id, {names}, weeks, cut, cancelled, \
                  CASE WHEN role IS NULL THEN '' ELSE '=' || role END AS k FROM d) AS r \
               GROUP BY GROUPING SETS ((distinct_id), (distinct_id, k))) \
         SELECT u.k, {counts} AS counts, u.weeks, u.cut, u.cancelled, \
           {first} AS first_seen, {signed} AS signed_up, {named} \
         FROM persons p RIGHT JOIN u ON p.person = u.distinct_id",
        merged = each(&|n| format!("bit_or({n}) AS {n}")),
        names = names.join(", "),
        named = each(&|n| format!("u.{n}")),
        counts = counts(f, "distinct_id"),
        first = micros("p.first_seen"),
        signed = micros("p.signed_up"),
    ))
}

impl People {
    /// The days of the last `back` days that are in no number of who was
    /// active, as `YYYY-MM-DD`.
    pub(crate) fn uncounted(&self, back: i64) -> Vec<String> {
        let old = |d: &&NaiveDate| (**d - NaiveDate::default()).num_days() >= self.today - back;
        let days = self.uncounted.iter().filter(old);
        days.map(NaiveDate::to_string).collect()
    }

    /// Count a row of [`people_sql`].
    fn add(&mut self, row: &Row<'_>, today: i64, back: i64, mondays: &Mondays) {
        if row.int(1) != Some(1) {
            return;
        }
        let days = ActiveDays::read(row, 7);
        let recent = days.recent(row.int(3) == Some(1));
        if let Some(k) = row.text(0) {
            if let Some(role) = k.strip_prefix('=') {
                self.roles.add(role, recent);
            }
            return;
        }
        let (first_seen, signed_up) = (row.int(5), row.int(6));
        let day = |t: i64| t.div_euclid(DAY);
        let week = first_seen.map(|t| mondays.week(t));
        self.weeks.add(row.int(2).unwrap_or(0), week, 1);
        self.all.add(recent);
        let first = first_seen.map(|t| today + 1 - day(t));
        if let Some(life) = life(recent, first, row.int(4) == Some(1)) {
            *self.lives.entry(life).or_default() += 1;
        }
        // Someone with an account before the period is back, not new, even
        // when the days read do not reach their last use.
        let known = signed_up.or(first_seen).map(day);
        for period in CADENCES.into_iter().filter(|c| days_read(*c) <= back) {
            let changes = self.changes.entry(period).or_default();
            // Yesterday is the bit 2.
            let used = |ago: i64| days.has(ago + 2);
            count_changes(changes, period, used, known.map(|d| today - d));
        }
    }
}

/// How long someone stayed who was active on the days `recent`, bits as in
/// [`ActiveDays`], and whose first visit ever was on the day of the bit
/// `first`. None without an active day, or when they were there before the
/// first whole day read (D-275).
fn life(recent: u128, first: Option<i64>, cancelled: bool) -> Option<Life> {
    let oldest = i64::from(recent.checked_ilog2()?);
    let last = i64::from(recent.trailing_zeros());
    let came = first.map_or(oldest, |f| f.max(oldest));
    (came <= crate::churn::WHOLE_DAYS + 1).then_some(Life {
        days: came - last,
        since: last - 1,
        cancelled,
    })
}

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used)]
    use openlens_query::{IdentityRows, IdentitySource, Limits};

    use super::*;

    /// The scan of the people covers what a daily and a weekly app need, and
    /// the bits hold the days of a monthly one.
    #[test]
    fn the_days_read_hold_every_period() {
        assert_eq!(days_read(Cadence::Weekly), BACK);
        assert!(days_read(Cadence::Daily) < BACK);
        let mut end = 0;
        for period in CADENCES {
            let back = days_read(period).max(BACK);
            assert!(back + 1 < WORD * words_for(back) as i64);
            let (start, length) = place(period);
            assert_eq!((start, length as i64), (end, period.period_days()));
            end += length;
        }
        assert_eq!(end, CURVES);
        assert!(DAYS + 1 < WORD * words_for(DAYS) as i64);
    }

    #[test]
    fn the_first_day_counts_only_after_the_time_of_the_clock() {
        let cut_day = DAYS + 1;
        let mut days = ActiveDays::default();
        for i in [1, 70, cut_day, cut_day + 1] {
            let at = usize::try_from(i / WORD).unwrap_or(0);
            days.0[at] |= 1 << (i % WORD);
        }
        assert!(days.has(70) && days.has(cut_day + 1) && !days.has(71));
        assert_eq!(days.recent(false), (1 << 1) | (1 << 70));
        assert_eq!(
            days.recent(true),
            (1 << 1) | (1 << 70) | (1 << cut_day),
            "never the day before"
        );
    }

    #[test]
    fn a_life_runs_from_the_first_visit_ever_to_the_last_interaction() {
        // Active today (1) and 10 days ago (11).
        let days = (1 << 1) | (1 << 11);
        let life = |first| life(days, first, false).map(|l| (l.days, l.since));
        assert_eq!(life(None), Some((10, 0)));
        assert_eq!(life(Some(5)), Some((10, 0)), "identified later");
        assert_eq!(life(Some(31)), Some((30, 0)));
        // There since the first whole day, and before it.
        assert_eq!(life(Some(DAYS)), Some((DAYS - 1, 0)));
        assert_eq!(life(Some(DAYS + 1)), None);
        assert_eq!(super::life(0, Some(3), true), None, "only cancelled");
    }

    /// Somebody anonymous has another id every day. A large app has millions
    /// of them over the days read, so they go before people are grouped. The
    /// queries of an app without them ask nothing more.
    #[tokio::test]
    async fn nobody_anonymous_takes_a_group() {
        let dir = tempfile::tempdir().unwrap();
        for anonymous_since in [None, Some(0)] {
            let rows = IdentityRows {
                anonymous_since,
                ..IdentityRows::default()
            };
            let who = IdentitySource(Arc::new(move |_: &str| Ok(Some(rows.clone()))));
            let q = QueryEngine::new(dir.path(), Limits::default()).with_identity(who);
            let (f, now) = (Filters::default(), Utc::now());
            let daily = q.daily("p").await.unwrap();
            let mondays = Mondays::at(&f, now).unwrap();
            let people = people_sql(&q, "p", None, &f, (now, BACK), &mondays, &[]).await;
            let features = features_sql("SELECT 1", &f, day_of(now), daily);
            for sql in [people.unwrap(), features] {
                let before = sql.contains(" AND is_followed(distinct_id) GROUP BY")
                    || sql.contains(" AND is_followed(distinct_id)) AS e GROUP BY");
                assert_eq!(before, anonymous_since.is_some(), "{sql}");
            }
        }
    }

    /// An app that sends an id as a feature: the answer says so, instead of
    /// taking the memory of the server.
    #[test]
    fn too_many_features_are_not_listed() {
        let mut groups = Groups::default();
        for i in 0..MOST {
            groups.add(&i.to_string(), 0b110);
        }
        groups.add("0", 0b110);
        assert!(!groups.too_many);
        assert_eq!(groups.iter().count(), MOST);
        for one_more in ["more", "again"] {
            groups.add(one_more, 0b110);
            assert!(groups.too_many && groups.iter().next().is_none());
        }
    }
}
