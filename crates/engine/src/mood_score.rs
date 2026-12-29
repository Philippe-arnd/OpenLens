//! How people feel (#1118, D-178): the mood check's answers (`$mood`,
//! #1083) as a net score with its range, read with the board over its
//! window and the window before, and per day for the tile's curve. Counts
//! only: no answer text is read, so the board, the week's story and their
//! share links never hold one.
//!
//! The net score is the share of *Great* minus the share of *Not great*,
//! from −100 to +100, given from the first answer with the count (D-215):
//! its range says how little a few answers mean. The range is the 95%
//! normal interval of a difference of two shares of the same answers,
//! computed with one answer more at each level: honest with a few dozen
//! answers, and never empty, even when every answer is the same. Two
//! windows are compared by their difference and its own range; whether
//! that is better or worse is the reader's to say.
//!
//! The same answers are read per feature (an answer's feature is its
//! page's, D-177), per account and per person (#1120). An account's figure
//! needs [`MIN_PEOPLE`] different people who answered, so it is never one
//! person's answer; a person's own answers are read only for a caller who
//! may read what users wrote (an admin, D-116).

use std::collections::BTreeMap;

use chrono::{DateTime, Utc};
use openlens_event::feedback::TEXT;
use openlens_event::mood::{LEVEL, LEVELS};
use openlens_event::names::{MOOD, MOOD_SHOWN};
use openlens_query::QueryEngine;
use serde::Serialize;
use serde_json::{Map, Value};

use crate::{Filters, Result, Span, int, text};

/// The normal quantile of a 95% range.
const Z: f64 = 1.96;

/// The fewest different people whose answers an account's figure shows
/// (#1084, question 5): under it, nothing, so no figure is one person's
/// answer.
pub const MIN_PEOPLE: i64 = 3;

/// The most answers of one person listed on their page, newest first.
pub const PERSON_ANSWERS: usize = 10;

/// The mood check's answers over a span: counts only.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct Answers {
    /// Answers per level: *Not great*, *Okay*, *Great*.
    pub levels: [i64; 3],
    /// Prompts shown (`$mood_shown`).
    pub shown: i64,
}

/// A net score, −100 to +100, with its 95% range; or the difference of
/// two scores, in points (−200 to +200), with the range of the difference.
#[derive(Debug, Clone, Copy, PartialEq, Serialize)]
pub struct Net {
    /// The share of *Great* minus the share of *Not great*, × 100.
    pub score: f64,
    /// The lowest the score likely is.
    pub low: f64,
    /// The highest the score likely is.
    pub high: f64,
}

impl Answers {
    /// Every answer.
    #[must_use]
    pub fn answers(&self) -> i64 {
        self.levels.iter().sum()
    }

    /// The share of the prompts shown that got an answer, at most 1 (a
    /// prompt shown just before the span may be answered in it); none
    /// when no prompt was shown.
    #[must_use]
    pub fn answer_rate(&self) -> Option<f64> {
        (self.shown > 0).then(|| (self.answers() as f64 / self.shown as f64).min(1.0))
    }

    /// The net score, −1 to 1, with one answer more at each level, and
    /// the variance of its estimate (D-178): never zero. None without an
    /// answer.
    fn adjusted(&self) -> Option<(f64, f64)> {
        let n = self.answers();
        if n < 1 {
            return None;
        }
        let [not_great, _, great] = self.levels;
        let m = (n + 3) as f64;
        let (g, b) = ((great + 1) as f64 / m, (not_great + 1) as f64 / m);
        let d = g - b;
        Some((d, (g + b - d * d) / m))
    }

    /// The net score and its range; none without an answer. The range
    /// always holds the score.
    #[must_use]
    pub fn net(&self) -> Option<Net> {
        let (d, var) = self.adjusted()?;
        let [not_great, _, great] = self.levels;
        let score = (great - not_great) as f64 / self.answers() as f64 * 100.0;
        let margin = Z * var.sqrt();
        Some(Net {
            score,
            low: ((d - margin).max(-1.0) * 100.0).min(score),
            high: ((d + margin).min(1.0) * 100.0).max(score),
        })
    }
}

/// The score of `now` less the one of `before`, in points, with the 95%
/// range of the difference: a range that holds 0 is a difference chance
/// alone could make. None unless both have an answer.
#[must_use]
pub fn change(now: &Answers, before: &Answers) -> Option<Net> {
    let ((d1, v1), (d0, v0)) = (now.adjusted()?, before.adjusted()?);
    let score = now.net()?.score - before.net()?.score;
    let (d, margin) = (d1 - d0, Z * (v1 + v0).sqrt());
    Some(Net {
        score,
        low: ((d - margin).max(-2.0) * 100.0).min(score),
        high: ((d + margin).min(2.0) * 100.0).max(score),
    })
}

/// How people feel over the board's window, against the window before.
#[derive(Debug, Clone, Default, PartialEq, Serialize)]
pub struct MoodScore {
    /// Answers *Not great* in the window.
    pub not_great: i64,
    /// Answers *Okay*.
    pub okay: i64,
    /// Answers *Great*.
    pub great: i64,
    /// Every answer of the window.
    pub answers: i64,
    /// Prompts shown in the window.
    pub shown: i64,
    /// The share of the prompts shown that got an answer, 0 to 1; none
    /// when no prompt was shown.
    pub answer_rate: Option<f64>,
    /// The net score with its range, −100 to +100; none without an
    /// answer.
    pub net: Option<Net>,
    /// The window before's net score; none without an answer in it.
    pub before: Option<Net>,
    /// The difference between the two scores, in points, with the range
    /// of the difference; none unless both have an answer.
    pub change: Option<Net>,
}

impl MoodScore {
    /// The score of `now` against `before`; none when neither showed a
    /// prompt or got an answer: an app that never asked shows nothing.
    #[must_use]
    pub fn of(now: Answers, before: Answers) -> Option<Self> {
        let quiet = |a: &Answers| a.shown == 0 && a.answers() == 0;
        if quiet(&now) && quiet(&before) {
            return None;
        }
        let [not_great, okay, great] = now.levels;
        Some(Self {
            not_great,
            okay,
            great,
            answers: now.answers(),
            shown: now.shown,
            answer_rate: now.answer_rate(),
            net: now.net(),
            before: before.net(),
            change: change(&now, &before),
        })
    }
}

/// A score as people read it: rounded, signed, a real minus, no "−0".
#[must_use]
pub fn show(v: f64) -> String {
    let r = v.round();
    if r == 0.0 {
        "0".to_owned()
    } else {
        format!("{r:+.0}").replacen('-', "−", 1)
    }
}

/// An answer's level, 1 to 3, from its properties; null for any other event.
pub(crate) fn level() -> String {
    format!(
        "CASE WHEN event = '{MOOD}' THEN TRY_CAST(regexp_match(properties, '\"\\{LEVEL}\":([1-3])')[1] AS BIGINT) END"
    )
}

/// The counts per level (`l1`, `l2`, `l3`) of rows with a `level` column.
pub(crate) fn per_level() -> &'static str {
    "sum(CASE WHEN level = 1 THEN 1 ELSE 0 END) AS l1, \
     sum(CASE WHEN level = 2 THEN 1 ELSE 0 END) AS l2, \
     sum(CASE WHEN level = 3 THEN 1 ELSE 0 END) AS l3"
}

/// The answers and prompts shown of `src` (an event source) where `w`
/// (a filters clause over a span) holds: one row.
#[must_use]
pub(crate) fn span_sql(src: &str, w: &str) -> String {
    format!(
        "SELECT sum(CASE WHEN event = '{MOOD_SHOWN}' THEN 1 ELSE 0 END) AS shown, {} \
         FROM (SELECT event, {} AS level FROM {src} \
         WHERE {w} AND event IN ('{MOOD}', '{MOOD_SHOWN}')) m",
        per_level(),
        level()
    )
}

/// The answers per day (`date` as `day`, the reader's day) of `src`
/// where `w` holds: a row per day with an answer.
#[must_use]
pub(crate) fn daily_sql(src: &str, w: &str, day: &str) -> String {
    format!(
        "SELECT date, {} FROM (SELECT {day} AS date, {} AS level FROM {src} \
         WHERE {w} AND event = '{MOOD}') m GROUP BY 1",
        per_level(),
        level()
    )
}

/// How people feel over `spans` (the window, then the window before) in
/// `src` (an event source) with the filters `f`, their days taken at `now`.
pub(crate) async fn read(
    q: &QueryEngine,
    project: &str,
    src: &str,
    f: &Filters,
    spans: (Span, Span),
    now: DateTime<Utc>,
) -> Result<Option<MoodScore>> {
    let (now_sql, before_sql) = (
        span_sql(src, &f.clause_span(spans.0, now)?),
        span_sql(src, &f.clause_span(spans.1, now)?),
    );
    let (a, b) = futures::try_join!(q.sql(project, &now_sql), q.sql(project, &before_sql))?;
    let first = |rows: &[Map<String, Value>]| rows.first().map(answers_of).unwrap_or_default();
    Ok(MoodScore::of(first(&a.rows), first(&b.rows)))
}

/// The answers of a row of [`span_sql`] or [`daily_sql`].
#[must_use]
pub(crate) fn answers_of(r: &Map<String, Value>) -> Answers {
    Answers {
        levels: [int(r, "l1"), int(r, "l2"), int(r, "l3")],
        shown: int(r, "shown"),
    }
}

/// How the people of one account feel (#1120): only from [`MIN_PEOPLE`]
/// different people who answered, the score with its range.
#[derive(Debug, Clone, Copy, PartialEq, Serialize)]
pub struct GroupMood {
    /// Different people who answered.
    pub people: i64,
    /// Their answers.
    pub answers: i64,
    /// The net score with its range, −100 to +100.
    pub net: Option<Net>,
}

impl GroupMood {
    /// The answers `a`, given by `people` different people; none under
    /// [`MIN_PEOPLE`].
    #[must_use]
    pub fn of(a: &Answers, people: i64) -> Option<Self> {
        (people >= MIN_PEOPLE).then(|| Self {
            people,
            answers: a.answers(),
            net: a.net(),
        })
    }
}

/// One answer of a person to the mood check (#1120), for a caller who may
/// read what users wrote (an admin, D-116): their page lists it.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct PersonAnswer {
    /// When (UTC), as the events say it.
    pub at: String,
    /// 1 (*Not great*), 2 (*Okay*) or 3 (*Great*).
    pub level: i64,
    /// What they wrote after *Not great*, while it is kept (90 days).
    #[serde(skip_serializing_if = "Option::is_none")]
    pub text: Option<String>,
    /// The feature of the page they answered on, when the map names one.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub feature: Option<String>,
}

/// A level in words, as the prompt offers it.
#[must_use]
pub fn level_word(level: i64) -> &'static str {
    match level {
        1 => "Not great",
        2 => "Okay",
        3 => "Great",
        _ => "Unknown",
    }
}

/// The answers and prompts shown on feature `key`'s pages over the last
/// `days` days and the `days` before, in `src` (an event source with the
/// map: an answer's feature is its page's, D-177) with the filters `f`:
/// how people feel there (#1120). None when its pages never asked.
pub(crate) async fn feature(
    q: &QueryEngine,
    project: &str,
    src: &str,
    f: &Filters,
    key: &str,
    days: i64,
) -> Result<Option<MoodScore>> {
    let q = q.with_params(&f.params()?);
    let (w, k) = (f.clause(2 * days)?, crate::lit(key)?);
    let cut = crate::before(Utc::now(), days * 86_400);
    let side = |prefix: &str, when: &str| {
        format!(
            "sum(CASE WHEN {when} AND event = '{MOOD_SHOWN}' THEN 1 ELSE 0 END) AS {prefix}shown, \
             sum(CASE WHEN {when} AND level = 1 THEN 1 ELSE 0 END) AS {prefix}l1, \
             sum(CASE WHEN {when} AND level = 2 THEN 1 ELSE 0 END) AS {prefix}l2, \
             sum(CASE WHEN {when} AND level = 3 THEN 1 ELSE 0 END) AS {prefix}l3"
        )
    };
    let sql = format!(
        "SELECT {}, {} FROM (SELECT event, timestamp, {} AS level FROM {src} \
         WHERE {w} AND feature = {k} AND event IN ('{MOOD}', '{MOOD_SHOWN}')) m",
        side("", &format!("timestamp >= {cut}")),
        side("b_", &format!("timestamp < {cut}")),
        level()
    );
    let r = q.sql(project, &sql).await?;
    let row = r.rows.first().cloned().unwrap_or_default();
    let of = |p: &str| Answers {
        levels: [
            int(&row, &format!("{p}l1")),
            int(&row, &format!("{p}l2")),
            int(&row, &format!("{p}l3")),
        ],
        shown: int(&row, &format!("{p}shown")),
    };
    Ok(MoodScore::of(of(""), of("b_")))
}

/// The answers per account over the last `days` days in `f`'s
/// environment, with the different people who gave them (#1120): only an
/// answer sent with its account counts, the team's own left out. And
/// whether the read was cut: other accounts have answers too.
pub(crate) async fn per_account(
    q: &QueryEngine,
    project: &str,
    f: &Filters,
    days: i64,
) -> Result<(BTreeMap<String, (Answers, i64)>, bool)> {
    let q = q.with_params(&f.params()?);
    let w = f.clause(days)?;
    let sql = format!(
        "SELECT account, {}, count(DISTINCT distinct_id) AS people \
         FROM (SELECT account, distinct_id, {} AS level FROM events \
         WHERE {w} AND event = '{MOOD}' AND account IS NOT NULL AND account <> '') m \
         GROUP BY account",
        per_level(),
        level()
    );
    let r = q.sql(project, &sql).await?;
    let felt = r
        .rows
        .iter()
        .filter_map(|r| Some((text(r, "account")?, (answers_of(r), int(r, "people")))))
        .collect();
    Ok((felt, r.truncated))
}

/// `who`'s latest answers over the last 90 days, newest first, at most
/// [`PERSON_ANSWERS`], in `src` (an event source): only for a caller who
/// may read what users wrote (#1120).
pub(crate) async fn person(
    q: &QueryEngine,
    project: &str,
    src: &str,
    who: &str,
) -> Result<Vec<PersonAnswer>> {
    let since = (Utc::now() - chrono::Duration::days(90)).format("%Y-%m-%d");
    let mut params = openlens_sqlgen::Params::new();
    let sql = format!(
        "SELECT CAST(timestamp AS VARCHAR) AS ts, {} AS level, feature, properties FROM {src} \
         WHERE date >= '{since}' AND distinct_id = {} AND event = '{MOOD}' \
         ORDER BY timestamp DESC LIMIT {PERSON_ANSWERS}",
        level(),
        crate::bind(&mut params, who)?
    );
    let q = q.with_params(&params);
    Ok(q.sql(project, &sql)
        .await?
        .rows
        .iter()
        .filter_map(|r| {
            let level = int(r, "level");
            LEVELS.contains(&level).then(|| PersonAnswer {
                at: text(r, "ts").unwrap_or_default(),
                level,
                text: text(r, "properties")
                    .and_then(|p| serde_json::from_str::<Value>(&p).ok())
                    .and_then(|v| v.get(TEXT).and_then(Value::as_str).map(str::to_owned))
                    .filter(|t| !t.trim().is_empty()),
                feature: text(r, "feature"),
            })
        })
        .collect())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn answers(not_great: i64, okay: i64, great: i64) -> Answers {
        Answers {
            levels: [not_great, okay, great],
            shown: 0,
        }
    }

    #[test]
    fn a_few_answers_give_a_score_whose_range_says_how_little_they_mean() {
        assert_eq!(answers(0, 0, 0).net(), None);
        let (one, many) = (answers(0, 0, 1), answers(0, 0, 100));
        let (one, many) = (one.net().unwrap(), many.net().unwrap());
        assert_eq!((one.score, many.score), (100.0, 100.0));
        assert!(one.low < 0.0 && many.low > 0.0, "{one:?} {many:?}");
    }

    #[test]
    fn the_range_is_never_empty_and_always_holds_the_score() {
        // Every answer the same: the score is ±100 or 0, the range is not.
        for a in [answers(0, 0, 10), answers(10, 0, 0), answers(0, 10, 0)] {
            let n = a.net().unwrap();
            assert!(n.low < n.high, "{a:?}: {n:?}");
            assert!(n.low <= n.score && n.score <= n.high, "{a:?}: {n:?}");
            assert!(n.low >= -100.0 && n.high <= 100.0, "{a:?}: {n:?}");
        }
        let all_great = answers(0, 0, 10).net().unwrap();
        assert_eq!(all_great.score, 100.0);
        assert_eq!(all_great.high, 100.0);
        assert!((40.0..60.0).contains(&all_great.low), "{all_great:?}");
        // More answers, a narrower range around the same score.
        let (few, many) = (answers(3, 3, 6), answers(30, 30, 60));
        let (f, m) = (few.net().unwrap(), many.net().unwrap());
        assert_eq!((f.score, m.score), (25.0, 25.0));
        assert!(m.high - m.low < f.high - f.low, "{f:?} {m:?}");
        for a in (0..=12).flat_map(|g| (0..=12 - g).map(move |b| answers(b, 12 - g - b, g))) {
            let n = a.net().unwrap();
            assert!(n.low <= n.score && n.score <= n.high, "{a:?}: {n:?}");
        }
    }

    #[test]
    fn a_change_comes_with_its_own_range() {
        let (good, bad) = (answers(2, 4, 24), answers(20, 6, 4));
        let (up, down) = (change(&good, &bad).unwrap(), change(&bad, &good).unwrap());
        assert!(up.low > 0.0 && down.high < 0.0, "{up:?} {down:?}");
        assert_eq!(up.score, -down.score);
        // A difference chance could make: its range holds zero.
        let same = change(&answers(4, 3, 5), &answers(3, 3, 6)).unwrap();
        assert!(same.low < 0.0 && same.high > 0.0, "{same:?}");
        assert_eq!(change(&good, &answers(0, 0, 0)), None);
    }

    #[test]
    fn an_app_that_never_asked_has_no_score() {
        assert_eq!(MoodScore::of(Answers::default(), Answers::default()), None);
        let few = MoodScore::of(
            Answers {
                levels: [1, 2, 3],
                shown: 12,
            },
            Answers::default(),
        )
        .unwrap();
        assert_eq!(few.answers, 6);
        assert!(few.net.is_some());
        assert_eq!(few.answer_rate, Some(0.5));
        assert_eq!(few.change, None);
        assert_eq!(show(-0.4), "0");
        assert_eq!(show(41.6), "+42");
        assert_eq!(show(-12.0), "−12");
    }

    #[test]
    fn an_account_shows_how_its_people_feel_only_from_three_people() {
        let a = answers(2, 3, 7);
        assert_eq!(GroupMood::of(&a, 2), None);
        let three = GroupMood::of(&a, 3).unwrap();
        assert_eq!((three.people, three.answers), (3, 12));
        assert_eq!(three.net, a.net());
        assert!(three.net.is_some());
        assert_eq!(
            (level_word(1), level_word(2), level_word(3)),
            ("Not great", "Okay", "Great")
        );
    }
}
