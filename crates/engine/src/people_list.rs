//! The people of a period as a list (`people.list`), a page at a time: who
//! was active, who is new or back, who left, and the days each was active.
//!
//! The states are those of the shape of use ([`crate::use_shape`]), and the
//! totals come from the scan it shares with People › Retention. The page is
//! sorted and cut in SQL, so nobody else is held. Only people known from one
//! day to the next are here ([`crate::population::FOLLOWED`]): somebody
//! measured anonymously has another id every day.
//!
//! A closed day comes from `person_day`, whatever the map it was rolled up
//! with, like the totals.

use std::collections::HashMap;

use chrono::Utc;
use openlens_featuremap::FeatureMap;
use openlens_query::{QueryEngine, STORED_PERSON_DAY};
use serde::Serialize;
use serde_json::{Map, Value};

use crate::board_detail::role_of;
use crate::person_days::date;
use crate::population::only_followed;
use crate::rhythm::Cadence;
use crate::use_shape::{days_read, growth, periods};
use crate::weeks::micros;
use crate::{Filters, INTERACTION, Result, bind, board_people, int, source, spans, text};

/// People on a page.
pub const PAGE: usize = 50;
/// The last page that can be read: each one sorts those before it again. A
/// search finds anybody further.
pub const LAST_PAGE: usize = 200;
/// People of the accounts that a search names, the last ones seen first.
pub const SEARCHED: usize = 1_000;

/// Microseconds in a day.
const DAY: i64 = 86_400_000_000;
/// Days in one number, whose sign is left alone.
const WORD: i64 = 60;

/// Which people are listed.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize)]
#[serde(rename_all = "lowercase")]
pub enum Keep {
    /// Everyone active in the period.
    #[default]
    All,
    /// Active for the first time.
    New,
    /// Active again after a period or more without use.
    Back,
    /// Active in the period before, and not in this one.
    Left,
}

impl Keep {
    /// The names a request may give.
    pub const NAMES: [&'static str; 4] = ["all", "new", "back", "left"];

    /// From a request value; none for any other.
    #[must_use]
    pub fn parse(v: &str) -> Option<Self> {
        match v {
            "all" => Some(Self::All),
            "new" => Some(Self::New),
            "back" => Some(Self::Back),
            "left" => Some(Self::Left),
            _ => None,
        }
    }

    /// The condition on the column `state`.
    fn sql(self) -> &'static str {
        match self {
            Self::All => "state <> 'left'",
            Self::New => "state = 'new'",
            Self::Back => "state = 'back'",
            Self::Left => "state = 'left'",
        }
    }
}

/// Where a person stands in the period.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "lowercase")]
pub enum State {
    /// Active for the first time.
    New,
    /// Active again after a period or more without use.
    Back,
    /// Active in the period and in the one before.
    Stayed,
    /// Active in the period before, and not in this one.
    Left,
}

/// What a search finds.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Search {
    /// The start of an id, in any case.
    pub start: String,
    /// The people of the named accounts whose name starts so.
    pub of_accounts: Vec<String>,
}

/// What to read.
#[derive(Debug, Clone, Copy)]
pub struct Ask<'a> {
    /// The period.
    pub period: Cadence,
    /// Which people.
    pub keep: Keep,
    /// Only those it finds.
    pub search: Option<&'a Search>,
    /// The page, from 1 to [`LAST_PAGE`].
    pub page: usize,
}

/// One person of the list.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct Listed {
    /// The app's user id.
    pub id: String,
    /// Their role, as last sent, in the words of the map.
    pub role: Option<String>,
    /// Their account, when it has enough known users to be named.
    pub account: Option<String>,
    /// They have an account with too few known users to be named.
    pub small_account: bool,
    /// The days they were active in the period, oldest first (UTC).
    pub days: Vec<String>,
    /// The last day they were active, today included (UTC).
    pub last_day: String,
    /// Where they stand.
    pub state: State,
}

/// How many people there are, whatever the search.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize)]
pub struct Totals {
    /// Active in the period.
    pub all: i64,
    /// Of them, active for the first time.
    pub new: i64,
    /// Of them, back after a period or more without use.
    pub back: i64,
    /// Active in the period before, and not in this one.
    pub left: i64,
}

/// What `people.list` returns.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct PeopleList {
    /// The environment read.
    pub environment: String,
    /// Days of the period.
    pub period_days: i64,
    /// Its first day (UTC).
    pub from: String,
    /// Its last day, yesterday.
    pub to: String,
    /// Which people are listed.
    pub state: Keep,
    /// The totals, whatever the state, the search and the page.
    pub totals: Totals,
    /// The page.
    pub page: usize,
    /// The people, the last ones active first, then by id.
    pub people: Vec<Listed>,
    /// There is a page after this one.
    pub more: bool,
    /// The search names accounts with more than [`SEARCHED`] people: only
    /// the last ones seen were looked for.
    pub search_cut: bool,
    /// Closed days that count for nobody: an old version rolled them up
    /// without the time people were active (D-148).
    pub uncounted_days: Vec<String>,
}

/// The page of the people of `project` that `f` and `ask` keep. Their role
/// and account are not in the events' daily tables: the command adds them.
///
/// # Errors
/// A filter is refused, or the days cannot be read.
pub async fn read(
    q: &QueryEngine,
    project: &str,
    map: Option<&FeatureMap>,
    f: &Filters,
    ask: Ask<'_>,
) -> Result<PeopleList> {
    let back = days_read(ask.period);
    // The scan that the shape of use shares: no other one when its page was
    // just read.
    let all = spans::people(q, project, map, f, back.max(spans::BACK)).await?;
    let changes = all
        .changes
        .get(&ask.period)
        .map(Vec::as_slice)
        .unwrap_or_default();
    let totals = growth(changes, all.today, ask.period)
        .last()
        .map_or_else(Totals::default, |g| Totals {
            all: g.active,
            new: g.new,
            back: g.back,
            left: g.left,
        });
    let n = ask.period.period_days();
    let today = Utc::now().timestamp().div_euclid(86_400);
    let (sql, params) = page_sql(q, project, map, f, ask).await?;
    let rows = q.with_params(&params).sql(project, &sql).await?.rows;
    let mut people: Vec<Listed> = rows.iter().filter_map(|r| listed(r, today, n)).collect();
    let more = people.len() > PAGE;
    people.truncate(PAGE);
    Ok(PeopleList {
        environment: f.environment.clone(),
        period_days: n,
        from: date(today - n),
        to: date(today - 1),
        state: ask.keep,
        totals,
        page: ask.page,
        people,
        more,
        search_cut: false,
        uncounted_days: all.uncounted(back),
    })
}

/// The active days that the bits of a row hold, for a period of `n` days
/// before `today`, oldest first.
fn active(r: &Map<String, Value>, today: i64, n: i64) -> Vec<String> {
    let on = |ago: i64| {
        let word = int(r, if ago < WORD { "w0" } else { "w1" });
        (word >> (ago % WORD)) & 1 == 1
    };
    (0..n)
        .rev()
        .filter(|ago| on(*ago))
        .map(|ago| date(today - 1 - ago))
        .collect()
}

/// A row of [`page_sql`], for a period of `n` days before `today`.
fn listed(r: &Map<String, Value>, today: i64, n: i64) -> Option<Listed> {
    Some(Listed {
        id: text(r, "who")?,
        role: None,
        account: None,
        small_account: false,
        days: active(r, today, n),
        last_day: date(int(r, "last").min(today)),
        state: match text(r, "state")?.as_str() {
            "new" => State::New,
            "back" => State::Back,
            "stayed" => State::Stayed,
            _ => State::Left,
        },
    })
}

/// How many days a query of [`day_rows`] reads.
#[derive(Clone, Copy)]
struct Window {
    /// Now.
    now: chrono::DateTime<Utc>,
    /// Days of the period, whose bits are given.
    n: i64,
    /// Days read before today, whole periods.
    read: i64,
}

/// The days of everybody as a query, a row per person and source: `who`, the
/// periods they were active in as bits (`used`, bit 0 the last one), their
/// last day, and the days of the period as bits (`w0`, `w1`), bit 0 being
/// yesterday.
async fn day_rows(
    q: &QueryEngine,
    project: &str,
    map: Option<&FeatureMap>,
    f: &Filters,
    Window { now, n, read }: Window,
) -> Result<String> {
    let (today, back) = (now.timestamp().div_euclid(86_400), read + 1);
    let all = spans::everyone(f);
    let (rolled, _) = board_people::days_of_any_map(q, project, now, back).await?;
    let (skip, rolled) = board_people::split(&rolled, now, back, &all, &role_of(map));
    let daily = q.daily(project).await?;
    // Days before yesterday. Today is −1.
    let ago = format!("({today} - 1 - t / {DAY})");
    let word = |i: i64| {
        let (from, to) = (i * WORD, n.min((i + 1) * WORD));
        format!(
            "bit_or(CASE WHEN {ago} >= {from} AND {ago} < {to} THEN 1 << ({ago} - {from}) END) AS w{i}"
        )
    };
    let marks = format!(
        "bit_or(CASE WHEN {ago} >= 0 AND {ago} < {read} THEN 1 << ({ago} / {n}) END) AS used, \
         max(t / {DAY}) AS last, {}, {}",
        word(0),
        word(1),
    );
    // The day the window starts in is in no period: its events, which are
    // of a closed day, are not read.
    let mut rows = format!(
        "SELECT who, {marks} FROM (SELECT distinct_id AS who, {t} AS t FROM {src} \
         WHERE {w}{skip} AND date >= '{first}' AND {INTERACTION}{followed}) AS e GROUP BY who",
        t = micros("timestamp"),
        src = source(map),
        w = all.clause_at(back, now)?,
        first = date(today - read),
        followed = only_followed(daily, "distinct_id"),
    );
    if let Some(w) = rolled {
        rows.push_str(&format!(
            " UNION ALL SELECT person_of(person) AS who, used, last, w0, w1 FROM \
             (SELECT person, {marks} FROM (SELECT person, {t} AS t FROM {STORED_PERSON_DAY} \
              WHERE {w} AND last_interaction_ts IS NOT NULL{followed}) AS r GROUP BY person) AS g",
            t = micros("last_interaction_ts"),
            followed = only_followed(daily, "person_of(person)"),
        ));
    }
    Ok(rows)
}

/// The days of the last `n`, up to yesterday (UTC), on which each of `ids`
/// was active, oldest first. Somebody who was not is absent.
///
/// # Errors
/// A filter is refused, or the days cannot be read.
pub async fn days_of(
    q: &QueryEngine,
    project: &str,
    map: Option<&FeatureMap>,
    f: &Filters,
    (ids, n): (&[&str], i64),
) -> Result<HashMap<String, Vec<String>>> {
    if ids.is_empty() {
        return Ok(HashMap::new());
    }
    let n = n.clamp(1, 2 * WORD);
    let now = Utc::now();
    let today = now.timestamp().div_euclid(86_400);
    let mut params = f.params()?;
    let rows = day_rows(q, project, map, f, Window { now, n, read: n }).await?;
    let of = crate::whole::among(&mut params, "who", ids);
    let sql = format!(
        "SELECT who, bit_or(w0) AS w0, bit_or(w1) AS w1 FROM ({rows}) AS d WHERE {of} \
         GROUP BY who LIMIT {}",
        ids.len()
    );
    let rows = q.with_params(&params).sql(project, &sql).await?.rows;
    Ok(rows
        .iter()
        .filter_map(|r| Some((text(r, "who")?, active(r, today, n))))
        .collect())
}

/// The query of a page and its values: the id, the state, the last day and
/// the days of the period as bits, bit 0 being yesterday.
///
/// The people are grouped by the id as it was stored, then by who they are,
/// as [`spans::people`] does. The states follow
/// [`crate::use_shape::count_changes`] for the last period.
async fn page_sql(
    q: &QueryEngine,
    project: &str,
    map: Option<&FeatureMap>,
    f: &Filters,
    ask: Ask<'_>,
) -> Result<(String, openlens_sqlgen::Params)> {
    let mut params = f.params()?;
    let now = Utc::now();
    let today = now.timestamp().div_euclid(86_400);
    let n = ask.period.period_days();
    let read = n * (periods(ask.period) + 1);
    let rows = day_rows(q, project, map, f, Window { now, n, read }).await?;
    let found = match ask.search {
        None => String::new(),
        Some(s) => {
            let start = bind(&mut params, &s.start.to_lowercase())?;
            let of: Vec<&str> = s.of_accounts.iter().map(String::as_str).collect();
            let of = crate::whole::among(&mut params, "who", &of);
            format!(" AND (starts_with(lower(who), {start}) OR {of})")
        }
    };
    // Asked once per person: `last` keeps the condition after the grouping
    // (see `spans::counts`).
    let counts = spans::counts(f, "u.distinct_id");
    let counts = format!("CASE WHEN u.last IS NULL THEN 0 ELSE {counts} END");
    let sql = format!(
        "WITH d AS ({rows}), \
         u AS (SELECT who AS distinct_id, coalesce(bit_or(used), 0) AS used, max(last) AS last, \
                 bit_or(w0) AS w0, bit_or(w1) AS w1 FROM d GROUP BY who), \
         k AS (SELECT u.distinct_id AS who, u.used AS used, u.last AS last, u.w0 AS w0, u.w1 AS w1, \
                 coalesce({known} / {DAY} < {today} - {n}, false) AS earlier \
               FROM persons p RIGHT JOIN u ON p.person = u.distinct_id \
               WHERE (u.used & 3) > 0 AND {counts} = 1), \
         s AS (SELECT who, last, w0, w1, \
                 CASE WHEN (used & 1) = 0 THEN 'left' WHEN (used & 2) = 2 THEN 'stayed' \
                      WHEN used > 1 OR earlier THEN 'back' ELSE 'new' END AS state FROM k) \
         SELECT who, state, last, w0, w1 FROM s WHERE {keep}{found} \
         ORDER BY last DESC, who LIMIT {limit} OFFSET {offset}",
        known = micros("coalesce(p.signed_up, p.first_seen)"),
        keep = ask.keep.sql(),
        limit = PAGE + 1,
        offset = ask.page.saturating_sub(1) * PAGE,
    );
    Ok((sql, params))
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    /// Bit 0 is yesterday, and the second number starts 60 days before it.
    #[test]
    fn the_days_of_a_person_are_read_from_their_bits() {
        let row = json!({ "who": "ann", "state": "stayed", "last": 20_001,
            "w0": 1 | (1_i64 << 59), "w1": 1 | (1_i64 << 23) });
        let row = row.as_object().cloned().unwrap_or_default();
        let days = |n| listed(&row, 20_000, n).map(|p| p.days).unwrap_or_default();
        assert_eq!(
            days(84),
            [
                date(19_999 - 83),
                date(19_999 - 60),
                date(19_999 - 59),
                date(19_999)
            ]
        );
        assert_eq!(days(28), [date(19_999)]);
        // A clock ahead of ours: never after today.
        let last = listed(&row, 20_000, 28).map(|p| p.last_day);
        assert_eq!(last, Some(date(20_000)));
    }

    #[test]
    fn the_numbers_hold_every_period() {
        for c in crate::rhythm::CADENCES {
            assert!(c.period_days() <= 2 * WORD);
            assert!(periods(c) + 1 < WORD);
        }
    }
}
