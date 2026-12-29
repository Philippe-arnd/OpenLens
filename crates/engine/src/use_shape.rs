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

use std::collections::BTreeMap;

use chrono::Utc;
use openlens_featuremap::FeatureMap;
use openlens_query::QueryEngine;
use serde::Serialize;
use serde_json::{Map, Value};

use crate::person_days::{PersonDays, date, epoch_day};
use crate::rhythm::{self, Cadence};
use crate::{Filters, Result, int, text};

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
    /// First day of the period (UTC).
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
    /// Closed days that could not be counted (D-070).
    pub unavailable_days: Vec<String>,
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

/// Periods whose change is given: two months of weeks, five times four
/// weeks, or twice twelve. One more is read before them.
fn periods(c: Cadence) -> i64 {
    match c {
        Cadence::Daily => 8,
        Cadence::Weekly => 5,
        Cadence::Monthly => 2,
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
            // With the features when the whole shape is asked for: the page
            // that shows both then reads it once.
            let r = rhythm::read(q, project, map, &all, ask.groups).await?;
            let from = if r.windows.learnt {
                "rhythm"
            } else {
                "default"
            };
            (r.windows.fits, from)
        }
    };
    let n = cadence.period_days();
    let count = periods(cadence);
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
    // The first day of the window is cut: one more day is read.
    let back = n * (count + 1) + 1;
    let now = Utc::now();
    let days = PersonDays::open(q, project, map, now, back).await?;
    let today = days.today();
    let whole = ask.feature.is_none() && ask.account.is_none();

    let rows = match &account {
        Some(only) => days.account_rows(f, back, only)?,
        None => days.rows(f, back)?,
    };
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
    let changes = growth_sql(
        &rows,
        "distinct_id",
        &feature,
        today,
        n,
        count,
        ask.feature.is_none(),
    );
    let last = match &account {
        Some(only) => days.account_rows(f, n + 1, only)?,
        None => days.rows(f, n + 1)?,
    };
    let curve = format!(
        "SELECT days, count(*) AS n FROM (SELECT distinct_id, count(DISTINCT day) AS days \
         FROM ({last}) d WHERE day < {today} AND day >= {first}{feature} GROUP BY distinct_id) a \
         GROUP BY days",
        first = today - n,
    );
    let groups = |column: &'static str| {
        let sql = groups_sql(&last, column, today, n);
        async move {
            if !(whole && ask.groups) {
                return Ok::<_, crate::EngineError>(Vec::new());
            }
            Ok(q.sql(project, &sql).await?.rows)
        }
    };
    let (changes, curve, roles, features) = futures::try_join!(
        async { Ok::<_, crate::EngineError>(q.sql(project, &changes).await?.rows) },
        async { Ok::<_, crate::EngineError>(q.sql(project, &curve).await?.rows) },
        groups("role"),
        groups("feature"),
    )?;

    // What is read from the events needs them on disk: the days whose
    // events are gone, whatever their rollups.
    let gone = if account.is_some() || (whole && ask.accounts) {
        let from = (now - chrono::Duration::days(back)).date_naive();
        crate::unavailable::days(q, project, from, &[], &[], now).await?
    } else {
        Vec::new()
    };
    let mut notes = Vec::new();
    let mut accounts = None;
    if whole && ask.accounts {
        if gone.is_empty() {
            let rows = days.account_rows(f, back, "")?;
            let sql = growth_sql(&rows, "account", "", today, n, count, false);
            // Beside the people: a slow read of the events does not take
            // the answer down.
            match q.sql(project, &sql).await {
                Ok(r) => {
                    let g = growth(&r.rows, today, n, count);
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
    let growth = growth(&changes, today, n, count);
    let active_days = spread(&curve, n);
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
        roles: grouped(&roles, n),
        features: grouped(&features, n),
        sentences,
        unavailable_days: if account.is_some() {
            gone
        } else {
            days.unavailable
        },
        notes,
    }))
}

/// One row per period `p` (0 is the last one, ending yesterday): how many
/// of the things named by `who` in `rows` were active, stayed from the
/// period before, came back, and are gone in the next one. `only` is a
/// further condition on the rows. With `known`, someone who had an account
/// before the period is back, not new, even when the days read do not
/// reach their last use.
fn growth_sql(
    rows: &str,
    who: &str,
    only: &str,
    today: i64,
    n: i64,
    count: i64,
    known: bool,
) -> String {
    let (join, earlier) = if known {
        (
            format!(
                " LEFT JOIN (SELECT person, {day} AS first FROM persons) s ON c.who = s.person",
                day = epoch_day("COALESCE(signed_up, first_seen)")
            ),
            format!("(c.older IS NULL AND s.first < {today} - {n} * (c.p + 1))"),
        )
    } else {
        (String::new(), "false".to_owned())
    };
    format!(
        "WITH a AS (SELECT DISTINCT {who} AS who, ({today} - 1 - day) / {n} AS p FROM ({rows}) d \
                    WHERE day < {today} AND day >= {first}{only}), \
         c AS (SELECT who, p, lag(p) OVER (PARTITION BY who ORDER BY p DESC) AS older, \
                 lead(p) OVER (PARTITION BY who ORDER BY p DESC) AS newer FROM a) \
         SELECT c.p AS p, count(*) AS active, \
                sum(CASE WHEN c.older = c.p + 1 THEN 1 ELSE 0 END) AS stayed, \
                sum(CASE WHEN c.older > c.p + 1 OR {earlier} THEN 1 ELSE 0 END) AS back, \
                sum(CASE WHEN c.newer IS NULL OR c.newer < c.p - 1 THEN 1 ELSE 0 END) AS gone \
         FROM c{join} GROUP BY c.p",
        first = today - n * (count + 1),
    )
}

/// The curve of the last period per value of `column`, for the values
/// with the most people.
fn groups_sql(rows: &str, column: &str, today: i64, n: i64) -> String {
    format!(
        "WITH g AS (SELECT {column} AS k, distinct_id, count(DISTINCT day) AS days FROM ({rows}) d \
                    WHERE day < {today} AND day >= {first} AND {column} IS NOT NULL \
                    GROUP BY {column}, distinct_id), \
         t AS (SELECT k, count(*) AS people FROM g GROUP BY k), \
         kept AS (SELECT k FROM t WHERE people >= {MIN_PEOPLE} ORDER BY people DESC, k LIMIT {GROUPS}) \
         SELECT g.k AS k, g.days AS days, count(*) AS n FROM g JOIN kept ON g.k = kept.k \
         GROUP BY g.k, g.days",
        first = today - n,
    )
}

/// The growth accounting from the rows of [`growth_sql`], oldest first,
/// from the first period with someone in it or in the one before.
fn growth(rows: &[Map<String, Value>], today: i64, n: i64, count: i64) -> Vec<Growth> {
    let at = |p: i64, k: &str| {
        rows.iter()
            .find(|r| int(r, "p") == p)
            .map_or(0, |r| int(r, k))
    };
    (0..count)
        .rev()
        .map(|p| {
            let (active, before) = (at(p, "active"), at(p + 1, "active"));
            let (stayed, back) = (at(p, "stayed"), at(p, "back"));
            let left = at(p + 1, "gone");
            let new = active - stayed - back;
            Growth {
                from: date(today - n * (p + 1)),
                to: date(today - n * p - 1),
                active,
                before,
                new,
                back,
                stayed,
                left,
                change: active - before,
                quick_ratio: (left > 0).then_some((new + back) as f64 / left.max(1) as f64),
            }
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

/// The groups from the rows of [`groups_sql`], the most people first.
fn grouped(rows: &[Map<String, Value>], n: i64) -> Vec<Group> {
    let mut by: BTreeMap<String, Vec<&Map<String, Value>>> = BTreeMap::new();
    for r in rows {
        if let Some(k) = text(r, "k") {
            by.entry(k).or_default().push(r);
        }
    }
    let mut out: Vec<Group> = by
        .into_iter()
        .map(|(key, rs)| {
            let active_days = spread(rs, n);
            Group {
                key,
                people: active_days.iter().sum(),
                active_days,
            }
        })
        .collect();
    // Stable: the names' order on a tie.
    out.sort_by_key(|g| std::cmp::Reverse(g.people));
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
        let g = growth(&rows, 20_000, 7, 5);
        assert_eq!(g.len(), rows.len());
        for x in &g {
            assert_eq!(x.new + x.back - x.left, x.change, "{x:?}");
            assert_eq!(x.active - x.before, x.change, "{x:?}");
        }
        assert!(g[0].quick_ratio.is_none(), "nobody could leave");
        let last = &g[g.len() - 1];
        assert!(last.from <= last.to && last.to == date(19_999));
        assert!(growth_sentence(last, 7).starts_with("More people left than came"));
        assert!(growth(&[], 20_000, 7, 5).is_empty());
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
