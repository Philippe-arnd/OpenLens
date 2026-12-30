//! The shape of use (#1105, D-227), which an average hides: how many
//! people were active on 1, 2 … N days of a period (the active-days
//! curve), and how the active people changed from one period to the next
//! (growth accounting): new, back, stayed and left, which add up exactly
//! to the change.
//!
//! The period follows the app's rhythm ([`crate::rhythm`]): a week for a
//! daily app, four weeks for a weekly one, twelve for a monthly one. Every
//! period is made of whole UTC days, the last one ending yesterday.
//!
//! Counts only (D-200): no word says whether the shape is good.

use chrono::Utc;
use openlens_featuremap::FeatureMap;
use openlens_query::QueryEngine;
use serde::Serialize;
use serde_json::{Map, Value};

use crate::person_days::{PersonDays, date, epoch_day};
use crate::rhythm::{self, Cadence};
use crate::spans::{self, Groups};
use crate::{Filters, Result, int};

/// Fewest people in a role, a feature or an account whose curve is shown:
/// under it, the curve would describe a person (as for the accounts).
pub const MIN_PEOPLE: i64 = crate::accounts::MIN_USERS;
/// Roles, and features, whose curves are listed.
const GROUPS: usize = 12;

/// What to read.
#[derive(Debug, Clone, Copy, Default)]
pub struct Ask<'a> {
    /// The period; none: the one that fits the app's rhythm.
    pub period: Option<Cadence>,
    /// Only the use of this feature.
    pub feature: Option<&'a str>,
    /// Only the people of this account.
    pub account: Option<&'a str>,
    /// Also the curves per role and per feature (never with `feature` or
    /// `account`).
    pub groups: bool,
    /// Also the growth accounting of the accounts (never with `feature`
    /// or `account`).
    pub accounts: bool,
}

/// The change in active people, or accounts, from one period to the next.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct Growth {
    /// First day of the period (UTC; on the board, the reader's).
    pub from: String,
    /// Its last day, included.
    pub to: String,
    /// Active in the period.
    pub active: i64,
    /// Active in the period before.
    pub before: i64,
    /// Active for the first time.
    pub new: i64,
    /// Active again after a period or more without use.
    pub back: i64,
    /// Active in both periods.
    pub stayed: i64,
    /// Active in the period before, and not in this one.
    pub left: i64,
    /// `active − before`, always `new + back − left`.
    pub change: i64,
    /// (`new` + `back`) ÷ `left`; none when nobody left.
    pub quick_ratio: Option<f64>,
}

impl Growth {
    /// The accounting of the period of `days` (its first and last), from the
    /// people active in it, `now`, and in the one before, `before`.
    pub(crate) fn between((from, to): (String, String), now: Change, before: Change) -> Self {
        let new = now.active - now.stayed - now.back;
        let (came, left) = (new + now.back, before.gone);
        Self {
            from,
            to,
            active: now.active,
            before: before.active,
            new,
            back: now.back,
            stayed: now.stayed,
            left,
            change: now.active - before.active,
            quick_ratio: (left > 0).then_some(came as f64 / left.max(1) as f64),
        }
    }
}

/// The active days of the people of one role or feature.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct Group {
    /// The role, or the feature's key.
    pub key: String,
    /// Its active people in the period.
    pub people: i64,
    /// How many were active on 1, 2 … N days.
    pub active_days: Vec<i64>,
}

/// What `use.shape` returns.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct Shape {
    /// The environment read.
    pub environment: String,
    /// The feature read, when one was asked for.
    pub feature: Option<String>,
    /// The account read, when one was asked for.
    pub account: Option<String>,
    /// Days of a period.
    pub period_days: i64,
    /// Where the period comes from: `rhythm` (learnt from the app),
    /// `default` (the rhythm is not known) or `asked`.
    pub period_from: &'static str,
    /// People active in the last period.
    pub people: i64,
    /// How many of them were active on 1, 2 … N days of it.
    pub active_days: Vec<i64>,
    /// The growth accounting of the people, oldest period first.
    pub growth: Vec<Growth>,
    /// The same for the accounts, when the app sends `account`.
    pub accounts: Option<Vec<Growth>>,
    /// The curve per role, the most people first.
    pub roles: Vec<Group>,
    /// The curve per feature, the most people first.
    pub features: Vec<Group>,
    /// The result in sentences.
    pub sentences: Vec<String>,
    /// Closed days that could not be counted: in the curves of the features
    /// only, unless a feature or an account was asked for (D-070, D-328).
    pub unavailable_days: Vec<String>,
    /// Closed days that count for nobody in the curves and the growth of
    /// everyone: an old version rolled them up without the time people were
    /// active (D-148). Empty for a feature or an account, whose
    /// `unavailable_days` hold them.
    pub uncounted_days: Vec<String>,
    /// What to know before reading it.
    pub notes: Vec<String>,
}

impl Shape {
    /// The last period's growth accounting.
    #[must_use]
    pub fn latest(&self) -> Option<&Growth> {
        self.growth.last()
    }
}

/// The shape in a few numbers, for `kpi_report` and the digest.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct Short {
    /// Days of a period.
    pub period_days: i64,
    /// Where the period comes from, as in [`Shape::period_from`].
    pub period_from: &'static str,
    /// People active on 1, 2 … N days of the last period.
    pub active_days: Vec<i64>,
    /// The change from the period before.
    pub growth: Growth,
    /// Both, in sentences: the change first.
    pub sentences: Vec<String>,
}

impl Short {
    /// Of a whole shape; none when nobody was active in its two last
    /// periods.
    #[must_use]
    pub fn of(s: Shape) -> Option<Self> {
        let growth = s.latest()?.clone();
        Some(Self {
            period_days: s.period_days,
            period_from: s.period_from,
            active_days: s.active_days,
            growth,
            sentences: s.sentences,
        })
    }
}

/// Periods whose change is given: twelve weeks, five times four weeks, or
/// twice twelve. One more is read before them.
pub(crate) fn periods(c: Cadence) -> i64 {
    match c {
        Cadence::Daily => 12,
        Cadence::Weekly => 5,
        Cadence::Monthly => 2,
    }
}

/// Days that the growth accounting of the periods `c` reads: the first one is
/// cut at the clock's time, so it is not counted.
pub(crate) fn days_read(c: Cadence) -> i64 {
    c.period_days() * (periods(c) + 1) + 1
}

/// The people, or accounts, active in one period.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub(crate) struct Change {
    /// Active in it.
    pub active: i64,
    /// Also active in the period before.
    pub stayed: i64,
    /// Not in the one before, but earlier.
    pub back: i64,
    /// Not active in the next one.
    pub gone: i64,
}

/// Add someone to `changes`, one per period of `c` and one before them, the
/// last period first. `used` says whether they were active so many days
/// before yesterday, and `known` how many days before today they had an
/// account, when it is known.
///
/// Someone with an account before the first period they were active in came
/// back in it: they are not new, even when the days read do not reach their
/// last use.
pub(crate) fn count_changes(
    changes: &mut Vec<Change>,
    c: Cadence,
    used: impl Fn(i64) -> bool,
    known: Option<i64>,
) {
    let n = c.period_days();
    let here: Vec<bool> = (0..=periods(c))
        .map(|p| (n * p..n * (p + 1)).any(&used))
        .collect();
    changes.resize(here.len(), Change::default());
    let Some(first) = here.iter().rposition(|active| *active) else {
        return;
    };
    let earlier = known.is_some_and(|days| days > n * (first as i64 + 1));
    for (p, (change, active)) in changes.iter_mut().zip(&here).enumerate() {
        if !active {
            continue;
        }
        change.active += 1;
        if here.get(p + 1) == Some(&true) {
            change.stayed += 1;
        } else if p < first || earlier {
            change.back += 1;
        }
        if p > 0 && here.get(p - 1) == Some(&false) {
            change.gone += 1;
        }
    }
}

/// The shape of use of `project` with the filters `f`. `None` when `ask`
/// names an account with fewer than [`MIN_PEOPLE`] people (who used the
/// feature, when it names one too). `map` is the
/// map in force with its version.
///
/// # Errors
/// A filter is refused, or the days cannot be read.
pub async fn read(
    q: &QueryEngine,
    project: &str,
    map: Option<(&FeatureMap, i64)>,
    f: &Filters,
    ask: Ask<'_>,
) -> Result<Option<Shape>> {
    let (cadence, period_from) = match ask.period {
        Some(c) => (c, "asked"),
        None => {
            // The app's rhythm, whoever is asked about.
            let all = Filters {
                role: None,
                release: None,
                ..f.clone()
            };
            let (_, fits) = rhythm::of_app(q, project, map.map(|(m, _)| m), &all).await?;
            let from = if fits.learnt { "rhythm" } else { "default" };
            (fits.fits, from)
        }
    };
    let n = cadence.period_days();
    let count = periods(cadence);
    let whole = ask.feature.is_none() && ask.account.is_none();
    let now = Utc::now();
    // The first day of the window is cut: one more day is read.
    let back = days_read(cadence);
    let days = PersonDays::open(q, project, map, now, back).await?;
    let mut notes = Vec::new();
    let used = if whole {
        everyone(q, project, map, f, cadence, ask.groups, &mut notes).await?
    } else {
        match part(q, project, &days, f, cadence, &ask).await? {
            Some(used) => used,
            None => return Ok(None),
        }
    };
    let q = &q.with_params(&f.params()?);

    // What is read from the events needs them on disk: the days whose
    // events are gone, whatever their rollups.
    let gone = if ask.account.is_some() || (whole && ask.accounts) {
        let from = (now - chrono::Duration::days(back)).date_naive();
        crate::unavailable::days(q, project, from, &[], &[], now).await?
    } else {
        Vec::new()
    };
    let mut accounts = None;
    if whole && ask.accounts {
        if gone.is_empty() {
            let rows = days.account_rows(f, back, "")?;
            let today = days.today();
            let sql = growth_sql(&rows, "account", "", today, cadence, false);
            // Beside the people: a slow read of the events does not take
            // the answer down.
            match q.sql(project, &sql).await {
                Ok(r) => {
                    let g = growth(&changes_of(&r.rows, cadence), today, cadence);
                    accounts = (!g.is_empty()).then_some(g);
                }
                Err(_) => notes.push("The accounts could not be read now.".to_owned()),
            }
        } else {
            notes.push(
                "The accounts are not counted: the events of some days are no longer on disk."
                    .to_owned(),
            );
        }
    }
    if accounts.is_some() {
        notes.push("An account is new when it was not seen in the periods read before.".to_owned());
    }
    if ask.feature.is_some() {
        notes.push(format!(
            "New to this feature means not seen on it in the days read before: someone who used it longer than {} days ago counts as new, not as back.",
            n * count
        ));
    }
    if period_from == "default" {
        notes.push(format!(
            "The app's rhythm is not known: the usual period of {n} days applies."
        ));
    }
    let growth = growth(&used.changes, used.today, cadence);
    let active_days = used.active_days;
    let people = active_days.iter().sum();
    let mut sentences: Vec<String> = growth
        .last()
        .map(|g| growth_sentence(g, n))
        .into_iter()
        .collect();
    sentences.extend(curve_sentence(&active_days));
    Ok(Some(Shape {
        environment: f.environment.clone(),
        feature: ask.feature.map(str::to_owned),
        account: ask.account.map(str::to_owned),
        period_days: n,
        period_from,
        people,
        active_days,
        growth,
        accounts,
        roles: used.roles,
        features: used.features,
        sentences,
        unavailable_days: if ask.account.is_some() {
            gone
        } else if whole {
            // Only the curve of each feature lacks them, and it reads the
            // last period.
            let first = (now - chrono::Duration::days(n)).date_naive().to_string();
            let mut unread = days.unavailable;
            unread.retain(|d| ask.groups && *d >= first);
            unread
        } else {
            days.unavailable
        },
        uncounted_days: used.uncounted,
        notes,
    }))
}

/// What a shape is made of.
#[derive(Default)]
struct Used {
    /// The day it was counted, in days since 1970 (UTC).
    today: i64,
    /// Who was active in each period, the last one first.
    changes: Vec<Change>,
    /// How many were active on 1, 2 … N days of the last period.
    active_days: Vec<i64>,
    /// The same per role.
    roles: Vec<Group>,
    /// The same per feature.
    features: Vec<Group>,
    /// [`Shape::uncounted_days`].
    uncounted: Vec<String>,
}

/// The use of the whole app, from the scans that the other blocks of People ›
/// Retention share (D-328), with that of each role and feature when `groups`
/// is set.
async fn everyone(
    q: &QueryEngine,
    project: &str,
    map: Option<(&FeatureMap, i64)>,
    f: &Filters,
    period: Cadence,
    groups: bool,
    notes: &mut Vec<String>,
) -> Result<Used> {
    let back = days_read(period).max(spans::BACK);
    let people = spans::people(q, project, map.map(|(m, _)| m), f, back).await?;
    let mut out = Used {
        today: people.today,
        changes: people.changes.get(&period).cloned().unwrap_or_default(),
        active_days: people.all.active_days(period),
        uncounted: people.uncounted(days_read(period)),
        ..Used::default()
    };
    if groups {
        let used = spans::features(q, project, map, f).await?;
        out.roles = most_used(&people.roles, period);
        out.features = most_used(&used.of, period);
        for (of, things) in [(&people.roles, "roles"), (&used.of, "features")] {
            if of.too_many {
                notes.push(rhythm::too_many(things).trim_start().to_owned());
            }
        }
    }
    Ok(out)
}

/// The curves of the [`GROUPS`] with the most people, of those with
/// [`MIN_PEOPLE`].
fn most_used(groups: &Groups, period: Cadence) -> Vec<Group> {
    let mut out: Vec<Group> = groups
        .iter()
        .map(|(key, of)| {
            let active_days = of.active_days(period);
            Group {
                key: key.clone(),
                people: active_days.iter().sum(),
                active_days,
            }
        })
        .filter(|g| g.people >= MIN_PEOPLE)
        .collect();
    out.sort_by(|a, b| b.people.cmp(&a.people).then_with(|| a.key.cmp(&b.key)));
    out.truncate(GROUPS);
    out
}

/// The use of the feature or the account that `ask` names, from `days`.
/// None when the account has fewer than [`MIN_PEOPLE`] people.
async fn part(
    q: &QueryEngine,
    project: &str,
    days: &PersonDays,
    f: &Filters,
    period: Cadence,
    ask: &Ask<'_>,
) -> Result<Option<Used>> {
    let mut params = f.params()?;
    let bad = |_| crate::EngineError::InvalidFilter("value");
    let feature = match ask.feature {
        Some(k) => format!(
            " AND feature = {}",
            params.set("shape_feature", k).map_err(bad)?
        ),
        None => String::new(),
    };
    let account = match ask.account {
        Some(a) => Some(format!(
            " AND account = {}",
            params.set("shape_account", a).map_err(bad)?
        )),
        None => None,
    };
    let q = &q.with_params(&params);
    let rows_of = |back: i64| match &account {
        Some(only) => days.account_rows(f, back, only),
        None => days.rows(f, back),
    };
    let rows = rows_of(days_read(period))?;
    if account.is_some() {
        // With a feature, of the people who used it: one person of a large
        // account is one person.
        let sql =
            format!("SELECT count(DISTINCT distinct_id) AS n FROM ({rows}) d WHERE true{feature}");
        let seen = q.sql(project, &sql).await?.rows;
        if seen.first().map_or(0, |r| int(r, "n")) < MIN_PEOPLE {
            return Ok(None);
        }
    }
    let (n, today) = (period.period_days(), days.today());
    let known = ask.feature.is_none();
    let changes = growth_sql(&rows, "distinct_id", &feature, today, period, known);
    let curve = curve_sql(&rows_of(n + 1)?, &feature, today, n);
    let (changes, curve) = futures::try_join!(q.sql(project, &changes), q.sql(project, &curve))?;
    Ok(Some(Used {
        today,
        changes: changes_of(&changes.rows, period),
        active_days: spread(&curve.rows, n),
        ..Used::default()
    }))
}

/// One row per period `p` (0 is the last one, ending yesterday): how many
/// of the things named by `who` in `rows` were active, stayed from the
/// period before, came back, and are gone in the next one, as
/// [`count_changes`] counts them. `only` is a further condition on the rows.
/// With `known`, someone who had an account before the period is back, not
/// new.
///
/// The periods someone was active in are the bits of one number, `used`,
/// and those with the same ones are counted together.
fn growth_sql(
    rows: &str,
    who: &str,
    only: &str,
    today: i64,
    period: Cadence,
    known: bool,
) -> String {
    let (n, count) = (period.period_days(), periods(period));
    let (join, earlier) = if known {
        (
            format!(
                " LEFT JOIN (SELECT person, {day} AS first FROM persons) s ON a.who = s.person",
                day = epoch_day("COALESCE(signed_up, first_seen)")
            ),
            format!("coalesce(s.first < {today} - {n} * (a.oldest + 1), false)"),
        )
    } else {
        (String::new(), "false".to_owned())
    };
    let periods: Vec<String> = (0..=count).map(|p| p.to_string()).collect();
    format!(
        "WITH d AS (SELECT {who} AS who, ({today} - 1 - day) / {n} AS p FROM ({rows}) r \
                    WHERE day < {today} AND day >= {first}{only}), \
         a AS (SELECT who, bit_or(1 << p) AS used, max(p) AS oldest FROM d GROUP BY who), \
         b AS (SELECT a.used AS used, {earlier} AS earlier FROM a{join}), \
         c AS (SELECT used, earlier, count(*) AS people FROM b GROUP BY used, earlier), \
         e AS (SELECT used, earlier, people, unnest(make_array({periods})) AS p FROM c), \
         g AS (SELECT p, people, earlier, (used >> p) & 1 AS here, used >> (p + 1) AS older, \
                 CASE WHEN p = 0 THEN 0 ELSE (used >> (p - 1)) & 1 END AS newer FROM e) \
         SELECT p, sum(people) AS active, \
                sum(CASE WHEN (older & 1) = 1 THEN people ELSE 0 END) AS stayed, \
                sum(CASE WHEN (older & 1) = 0 AND (older > 0 OR earlier) THEN people ELSE 0 END) AS back, \
                sum(CASE WHEN newer = 0 THEN people ELSE 0 END) AS gone \
         FROM g WHERE here = 1 GROUP BY p",
        periods = periods.join(", "),
        first = today - n * (count + 1),
    )
}

/// The curve of the last period in `rows`, those that pass `only`.
fn curve_sql(rows: &str, only: &str, today: i64, n: i64) -> String {
    format!(
        "SELECT days, count(*) AS n FROM \
         (SELECT distinct_id, count(DISTINCT day) AS days FROM ({rows}) d \
          WHERE day < {today} AND day >= {first}{only} GROUP BY distinct_id) g GROUP BY days",
        first = today - n,
    )
}

/// The periods in the rows of [`growth_sql`], the last one first.
fn changes_of(rows: &[Map<String, Value>], period: Cadence) -> Vec<Change> {
    let at = |p: i64, k: &str| {
        rows.iter()
            .find(|r| int(r, "p") == p)
            .map_or(0, |r| int(r, k))
    };
    (0..=periods(period))
        .map(|p| Change {
            active: at(p, "active"),
            stayed: at(p, "stayed"),
            back: at(p, "back"),
            gone: at(p, "gone"),
        })
        .collect()
}

/// The growth accounting of the periods `changes`, the last one first, on
/// the day `today`: the oldest first, from the first period with someone in
/// it or in the one before.
pub(crate) fn growth(changes: &[Change], today: i64, period: Cadence) -> Vec<Growth> {
    let n = period.period_days();
    let at = |p: i64| {
        let change = usize::try_from(p).ok().and_then(|p| changes.get(p));
        change.copied().unwrap_or_default()
    };
    (0..periods(period))
        .rev()
        .map(|p| {
            let days = (date(today - n * (p + 1)), date(today - n * p - 1));
            Growth::between(days, at(p), at(p + 1))
        })
        .skip_while(|g| g.active == 0 && g.before == 0)
        .collect()
}

/// `n` counts from rows of (`days`, `n`): the people active on 1, 2 … `n`
/// days.
fn spread<'a>(rows: impl IntoIterator<Item = &'a Map<String, Value>>, n: i64) -> Vec<i64> {
    let mut out = vec![0; usize::try_from(n).unwrap_or(0)];
    for r in rows {
        let slot = usize::try_from(int(r, "days") - 1).ok();
        if let Some(x) = slot.and_then(|i| out.get_mut(i)) {
            *x += int(r, "n");
        }
    }
    out
}

/// "1 person" or "3 people".
fn people(n: i64) -> String {
    if n == 1 {
        "1 person".to_owned()
    } else {
        format!("{n} people")
    }
}

/// The change in a sentence.
fn growth_sentence(g: &Growth, n: i64) -> String {
    if g.active == 0 && g.before == 0 {
        return format!("Nobody was active in the last {n} days, nor in the {n} before.");
    }
    let came = g.new + g.back;
    let lead = match g.left.cmp(&came) {
        std::cmp::Ordering::Greater => "More people left than came",
        std::cmp::Ordering::Less => "More people came than left",
        std::cmp::Ordering::Equal => "As many people came as left",
    };
    format!(
        "{lead} in the last {n} days: {came} came ({} new, {} back), {} left, and {} stayed.",
        g.new, g.back, g.left, g.stayed
    )
}

/// The curve in a sentence; none when nobody was active.
fn curve_sentence(days: &[i64]) -> Option<String> {
    let total: i64 = days.iter().sum();
    if total == 0 {
        return None;
    }
    let once = days.first().copied().unwrap_or(0);
    let half = days.len().div_ceil(2);
    let often: i64 = days.iter().skip(half.saturating_sub(1)).sum();
    Some(format!(
        "Of {} active, {once} came on one day only and {often} on {half} days or more of {}.",
        people(total),
        days.len()
    ))
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn row(v: Value) -> Map<String, Value> {
        v.as_object().cloned().unwrap_or_default()
    }

    #[test]
    fn growth_adds_up_to_the_change_and_starts_where_use_starts() {
        // Three periods of data out of five: 10, then 12, then 7.
        let rows = [
            row(json!({"p": 2, "active": 10, "stayed": 0, "back": 0, "gone": 4})),
            row(json!({"p": 1, "active": 12, "stayed": 6, "back": 0, "gone": 7})),
            row(json!({"p": 0, "active": 7, "stayed": 5, "back": 1, "gone": 7})),
        ];
        let changes = |rows: &[Map<String, Value>]| changes_of(rows, Cadence::Daily);
        let g = growth(&changes(&rows), 20_000, Cadence::Daily);
        assert_eq!(g.len(), rows.len());
        for x in &g {
            assert_eq!(x.new + x.back - x.left, x.change, "{x:?}");
            assert_eq!(x.active - x.before, x.change, "{x:?}");
        }
        assert!(g[0].quick_ratio.is_none(), "nobody could leave");
        let last = &g[g.len() - 1];
        assert!(last.from <= last.to && last.to == date(19_999));
        assert!(growth_sentence(last, 7).starts_with("More people left than came"));
        assert!(growth(&changes(&[]), 20_000, Cadence::Daily).is_empty());
    }

    #[test]
    fn the_curve_counts_everyone_once() {
        let rows = [
            row(json!({"days": 1, "n": 30})),
            row(json!({"days": 5, "n": 4})),
            row(json!({"days": 7, "n": 2})),
            // Never past the period.
            row(json!({"days": 9, "n": 1})),
        ];
        let c = spread(&rows, 7);
        assert_eq!(c.len(), 7);
        assert_eq!(c.iter().sum::<i64>(), 36);
        let said = curve_sentence(&c).unwrap_or_default();
        assert!(
            said.contains("36 people") && said.contains("30 came on one day"),
            "{said}"
        );
        assert!(said.contains("6 on 4 days or more of 7"), "{said}");
        assert!(curve_sentence(&[0; 7]).is_none());
    }
}
