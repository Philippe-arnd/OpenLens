//! Where the board's people blocks read from (#492, D-040): users (DAU,
//! WAU, MAU), known, anonymous, roles, role × feature, features and the
//! daily active series count people per day, so a closed day can come
//! from its `person_day` rows (D-038) instead of its events.
//!
//! Each block reads one row per person, environment, release, role,
//! feature and UTC day: `person_day` for a day that is closed, entirely
//! inside the block's window, rolled up, and rolled with the feature map
//! in force; the events, grouped the same way, for every other day
//! (today, yesterday, the day the window starts in, a day not rolled up
//! yet, or one rolled with another map). Days never overlap, so a person
//! is counted once.
//!
//! The blocks that count people per day of the reader's zone (the daily
//! active series, the features' active days, the daily curves) read the
//! same days, in every zone, through [`People::days_in`] (#1197, D-262).
//! The release states do so too, through [`on_local_days`] (D-267).

use chrono::{DateTime, NaiveDate, Offset, TimeZone, Utc};

use super::*;

/// The board's people rows over a window: which days come from the
/// rollup, and how to read the rest from the events.
pub(crate) struct People<'a> {
    /// The board's event source: the events, with the map's roles and features.
    pub src: &'a str,
    /// The canonical role of a raw `role`: the map's lookup, or `role`.
    pub role: String,
    /// Whether an event is a completed task, on the board's source (the
    /// rule `person_day` counts `successes` with, D-038).
    pub task: &'a str,
    /// Closed days whose `person_day` rows were rolled with the map in
    /// force, oldest first.
    pub rolled: Vec<NaiveDate>,
    /// The board's clock: windows and days are cut at this instant.
    pub now: DateTime<Utc>,
}

impl People<'_> {
    /// A table of people rows for the filters `f` over the last `days`
    /// days: `distinct_id`, `environment`, `release`, `role` (canonical),
    /// `feature`, `events`, `successes` (completed tasks), `first_ts` and
    /// `last_ts` (the first and last event of the row) and `day` (the UTC
    /// day). A person active since a time inside the window
    /// is one with a row whose `last_ts` is at or after it.
    pub(crate) fn rows(&self, f: &Filters, days: i64) -> Result<String> {
        self.rows_in(f, Span::days(days))
    }

    /// [`People::rows`] over any span of time (D-055): the release window
    /// and the same length before it.
    pub(crate) fn rows_in(&self, f: &Filters, span: Span) -> Result<String> {
        let (skip, rolled) = split_span(&self.rolled, self.now, span, f, &self.role);
        let events = format!(
            "SELECT distinct_id, environment, release, role, feature, count(*) AS events, \
             sum(CASE WHEN {task} THEN 1 ELSE 0 END) AS successes, \
             min(timestamp) AS first_ts, max(timestamp) AS last_ts, date AS day \
             FROM {src} WHERE {w}{skip} \
             GROUP BY distinct_id, environment, release, role, feature, date",
            task = self.task,
            src = self.src,
            w = f.clause_span(span, self.now)?,
        );
        let Some(w) = rolled else {
            return Ok(format!("({events}) AS people"));
        };
        let role = &self.role;
        Ok(format!(
            "({events} UNION ALL SELECT person AS distinct_id, environment, release, \
             {role} AS role, feature, events, successes, first_ts, last_ts, date AS day \
             FROM person_day WHERE {w}) AS people"
        ))
    }

    /// A table of who was there on each day of the reader's zone over
    /// `span`: `distinct_id`, `feature` (with `by_feature`), `day`
    /// (`YYYY-MM-DD`) and `events`, which adds up over the span, not per
    /// day.
    ///
    /// It starts from one row per person and UTC day, chosen as in
    /// [`People::rows_in`], and put on its local days by [`on_local_days`].
    pub(crate) fn days_in(&self, f: &Filters, span: Span, by_feature: bool) -> Result<String> {
        let (skip, rolled) = split_span(&self.rolled, self.now, span, f, &self.role);
        let feature = if by_feature { ", feature" } else { "" };
        let mut rows = format!(
            "SELECT distinct_id{feature}, date AS day, count(*) AS events, \
             min(timestamp) AS first_ts, max(timestamp) AS last_ts \
             FROM {src} WHERE {w}{skip} GROUP BY distinct_id{feature}, date",
            src = self.src,
            w = f.clause_span(span, self.now)?,
        );
        if let Some(w) = rolled {
            rows.push_str(&format!(
                " UNION ALL SELECT person AS distinct_id{feature}, date AS day, events, \
                 first_ts, last_ts FROM person_day WHERE {w}"
            ));
        }
        let ago = |secs| (self.now - Duration::seconds(secs)).date_naive();
        let keys = format!("distinct_id{feature}");
        on_local_days(f, (ago(span.start), ago(span.end)), &keys, &rows)
    }
}

/// The table `days` of who was there on each day of the reader's zone:
/// `keys`, `day` (`YYYY-MM-DD`), `events`, which adds up over the days
/// `from` to `to` (UTC) the rows cover, not per day, and `first_ts`, a time
/// the person was there that day. `rows` selects `keys`, `day` (a UTC day),
/// `events`, `first_ts` and `last_ts`, one row or more per person and UTC
/// day.
///
/// A UTC day touches at most two days of a zone, one after the other, so
/// the row's events are on the day of its first one, on the day of its last
/// one, or on both: it counts on these days and no other. Its events are all
/// put on the first, to count once (D-262). `first_ts` is the first event of
/// the row on the first day, and the last one on the second, the only event
/// known there (D-267): the first moment of a day is exact in UTC.
pub(crate) fn on_local_days(
    f: &Filters,
    (from, to): (NaiveDate, NaiveDate),
    keys: &str,
    rows: &str,
) -> Result<String> {
    if utc_days(&f.tz, from, to) {
        return Ok(format!("({rows}) AS days"));
    }
    let (first, last) = (f.local("first_ts")?, f.local("last_ts")?);
    Ok(format!(
        "(SELECT {keys}, CAST(day AS VARCHAR) AS day, \
         CASE WHEN day = first_day THEN events ELSE 0 END AS events, \
         CASE WHEN day = first_day THEN first_ts ELSE last_ts END AS first_ts FROM \
         (SELECT {keys}, events, first_ts, last_ts, first_day, \
          unnest(make_array(first_day, nullif(last_day, first_day))) AS day FROM \
          (SELECT {keys}, events, first_ts, last_ts, CAST({first} AS DATE) AS first_day, \
           CAST({last} AS DATE) AS last_day FROM ({rows}) AS r) AS d) AS u \
         WHERE day IS NOT NULL) AS days"
    ))
}

/// The closed days a per-day rollup `table` (`person_day`, `session_day`)
/// can give for `project` over the last 90 days: rolled up (D-025) with
/// the map version `version` (none on both sides without a map). A day
/// rolled with another map, or not rolled up, is absent and is read from
/// its events (#489).
pub(crate) async fn rolled_days(
    q: &QueryEngine,
    project: &str,
    table: &'static str,
    version: Option<i64>,
    now: DateTime<Utc>,
) -> Result<Vec<NaiveDate>> {
    rolled_days_back(q, project, table, version, now, 90).await
}

/// [`rolled_days`] over the last `back` days: the release window and its
/// comparison reach up to 180 days back (D-055).
pub(crate) async fn rolled_days_back(
    q: &QueryEngine,
    project: &str,
    table: &'static str,
    version: Option<i64>,
    now: DateTime<Utc>,
    back: i64,
) -> Result<Vec<NaiveDate>> {
    days_of(q, project, table, version, now, back, "date").await
}

/// The days of `person_day` that both [`rolled_days_back`] and
/// [`with_interactions`] keep, in one read.
pub(crate) async fn interaction_days_back(
    q: &QueryEngine,
    project: &str,
    version: Option<i64>,
    now: DateTime<Utc>,
    back: i64,
) -> Result<Vec<NaiveDate>> {
    days_of(q, project, "person_day", version, now, back, "interactions").await
}

/// [`rolled_days_back`], of the days whose rows all carry `column`.
async fn days_of(
    q: &QueryEngine,
    project: &str,
    table: &'static str,
    version: Option<i64>,
    now: DateTime<Utc>,
    back: i64,
    column: &'static str,
) -> Result<Vec<NaiveDate>> {
    let last = openlens_query::last_closed(now);
    let since = (now - Duration::days(back)).date_naive();
    let sql = format!(
        "SELECT date, count(*) AS n, count({column}) AS carried, \
         count(map_version) AS versioned, \
         min(map_version) AS lo, max(map_version) AS hi FROM {table} \
         WHERE date > '{since}' AND date <= '{last}' GROUP BY date"
    );
    let mut days: Vec<NaiveDate> = q
        .sql(project, &sql)
        .await?
        .rows
        .iter()
        .filter(|r| int(r, "carried") == int(r, "n"))
        .filter(|r| match version {
            None => int(r, "versioned") == 0,
            Some(v) => int(r, "versioned") == int(r, "n") && int(r, "lo") == v && int(r, "hi") == v,
        })
        .filter_map(|r| {
            let d = NaiveDate::parse_from_str(&text(r, "date")?, "%Y-%m-%d").ok()?;
            (d > since && d <= last).then_some(d)
        })
        .collect();
    days.sort_unstable();
    Ok(days)
}

/// The `days` whose `person_day` rows all carry the interaction columns
/// (#937, D-148). A day rolled up before they existed is read from its
/// events until the background pass rolls it up again.
pub(crate) async fn with_interactions(
    q: &QueryEngine,
    project: &str,
    days: &[NaiveDate],
) -> Result<Vec<NaiveDate>> {
    let (Some(first), Some(last)) = (days.iter().min(), days.iter().max()) else {
        return Ok(Vec::new());
    };
    let sql = format!(
        "SELECT date, count(*) AS n, count(interactions) AS counted FROM person_day \
         WHERE date >= '{first}' AND date <= '{last}' GROUP BY date"
    );
    let full: std::collections::HashSet<NaiveDate> = q
        .sql(project, &sql)
        .await?
        .rows
        .iter()
        .filter(|r| int(r, "counted") == int(r, "n"))
        .filter_map(|r| NaiveDate::parse_from_str(&text(r, "date")?, "%Y-%m-%d").ok())
        .collect();
    Ok(days.iter().copied().filter(|d| full.contains(d)).collect())
}

/// The closed days of the last `back` days that `person_day` gives for who
/// was there and who did something, whatever the map each was rolled up with
/// (D-328). A day rolled up before the interaction columns existed is read
/// from its events, unless they are gone: its rows then still say who was
/// there, not who did something. The second list names these days (#1277).
pub(crate) async fn days_of_any_map(
    q: &QueryEngine,
    project: &str,
    now: DateTime<Utc>,
    back: i64,
) -> Result<(Vec<NaiveDate>, Vec<NaiveDate>)> {
    days_with(q, project, now, back, ("person_day", "interactions")).await
}

/// [`days_of_any_map`] for any daily `table` that gained a `column` after
/// days were rolled up, which is never null in a row made since.
pub(crate) async fn days_with(
    q: &QueryEngine,
    project: &str,
    now: DateTime<Utc>,
    back: i64,
    (table, column): (&'static str, &'static str),
) -> Result<(Vec<NaiveDate>, Vec<NaiveDate>)> {
    let last = openlens_query::last_closed(now);
    let since = (now - Duration::days(back)).date_naive();
    let sql = format!(
        "SELECT date, count(*) AS n, count({column}) AS counted FROM {table} \
         WHERE date > '{since}' AND date <= '{last}' GROUP BY date"
    );
    let (mut days, mut older) = (Vec::new(), Vec::new());
    for r in &q.sql(project, &sql).await?.rows {
        let day = text(r, "date").and_then(|d| NaiveDate::parse_from_str(&d, "%Y-%m-%d").ok());
        let Some(day) = day.filter(|d| *d > since && *d <= last) else {
            continue;
        };
        if int(r, "counted") == int(r, "n") {
            days.push(day);
        } else {
            older.push(day);
        }
    }
    if let (Some(first), Some(last)) = (older.iter().min(), older.iter().max()) {
        let gone = q.days_without_events(project, *first, *last).await?;
        older.retain(|d| gone.contains(d));
        days.extend(&older);
    }
    days.sort_unstable();
    older.sort_unstable();
    Ok((days, older))
}

/// How a window of `days` days at `now`, with the filters `f`, splits
/// between the `rolled` days and the events: the condition that keeps the
/// events to the days not read from the rollup (empty when every day is
/// read from the events), and the rollup's WHERE clause for the rolled
/// days entirely inside the window (none when no day qualifies). `role`
/// maps the rollup's raw role to the canonical one.
pub(crate) fn split(
    rolled: &[NaiveDate],
    now: DateTime<Utc>,
    days: i64,
    f: &Filters,
    role: &str,
) -> (String, Option<String>) {
    split_span(rolled, now, Span::days(days), f, role)
}

/// The first UTC day entirely inside `span` at `now`: the one it starts in
/// when it starts at midnight, as whole days do (D-373), else the next.
pub(crate) fn first_whole_day(now: DateTime<Utc>, span: Span) -> NaiveDate {
    let start = now - Duration::seconds(span.start);
    let day = start.date_naive();
    if start.time() == chrono::NaiveTime::MIN {
        day
    } else {
        day.succ_opt().unwrap_or(day)
    }
}

/// [`split`] for any span of time (D-055): a rolled day is read from the
/// rollup when it lies entirely inside the span, from its
/// [`first_whole_day`] to the last one before the day it ends in.
///
/// The events side names the days it reads (`date IN (…)`), never the
/// ones it skips: the scan then lists only those days' partitions,
/// whatever the plan makes of the rest of the clause (D-062). A span that
/// ends at midnight has nothing of the day that starts then.
pub(crate) fn split_span(
    rolled: &[NaiveDate],
    now: DateTime<Utc>,
    span: Span,
    f: &Filters,
    role: &str,
) -> (String, Option<String>) {
    let cutoff = (now - Duration::seconds(span.start)).date_naive();
    let first = first_whole_day(now, span);
    let end = now - Duration::seconds(span.end);
    let until = end.date_naive();
    let ends_whole = end.time() == chrono::NaiveTime::MIN;
    let inside: std::collections::BTreeSet<NaiveDate> = rolled
        .iter()
        .copied()
        .filter(|d| *d >= first && *d < until)
        .collect();
    if inside.is_empty() {
        return (String::new(), None);
    }
    let quoted = |d: &NaiveDate| format!("'{}'", d.format("%Y-%m-%d"));
    let list = inside.iter().map(quoted).collect::<Vec<_>>().join(", ");
    // Every other day of the span: those it has only a part of at least.
    let open = cutoff
        .iter_days()
        .take_while(|d| *d < until || (*d == until && !ends_whole))
        .filter(|d| !inside.contains(d))
        .map(|d| quoted(&d))
        .collect::<Vec<_>>()
        .join(", ");
    // The same filters as `Filters::clause`, on the rollup's columns.
    let mut w = format!("date IN ({list}) AND environment = $env");
    if f.role.is_some() {
        w.push_str(&format!(" AND {role} = $role"));
    }
    if f.release.is_some() {
        w.push_str(" AND release = $release");
    }
    if !f.internal {
        w.push_str(" AND NOT is_internal(person)");
    }
    let events = if open.is_empty() {
        " AND false".to_owned()
    } else {
        format!(" AND date IN ({open})")
    };
    (events, Some(w))
}

/// Whether every day from `from` to `to` starts and ends on a UTC
/// midnight in the zone `tz`, so its days are the UTC days of the rollup
/// (D-040): a row's day is then its `date`, with nothing to work out
/// ([`on_local_days`]). A zone with an offset, or a day with a change of
/// offset, is not.
fn utc_days(tz: &str, from: NaiveDate, to: NaiveDate) -> bool {
    if tz == "UTC" {
        return true;
    }
    let Ok(zone) = tz.parse::<chrono_tz::Tz>() else {
        return false;
    };
    from.iter_days()
        .take_while(|d| *d <= to.succ_opt().unwrap_or(to))
        .all(|d| {
            let midnight = d.and_time(chrono::NaiveTime::MIN);
            zone.offset_from_utc_datetime(&midnight)
                .fix()
                .local_minus_utc()
                == 0
        })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn day(s: &str) -> NaiveDate {
        NaiveDate::parse_from_str(s, "%Y-%m-%d").unwrap_or_default()
    }

    /// The days an events-side condition names, in order.
    fn named(skip: &str) -> Vec<String> {
        skip.split('\'')
            .skip(1)
            .step_by(2)
            .map(str::to_owned)
            .collect()
    }

    #[test]
    fn with_every_closed_day_rolled_the_events_side_reads_only_the_open_days() {
        // 90 days at noon: every closed day is rolled up, as bench-gen
        // leaves a data dir (#452).
        let now = day("2026-03-31")
            .and_hms_opt(12, 0, 0)
            .unwrap_or_default()
            .and_utc();
        let last = openlens_query::last_closed(now);
        let first = (now - Duration::days(90)).date_naive();
        let rolled: Vec<NaiveDate> = first.iter_days().take_while(|d| *d <= last).collect();
        let f = Filters::default();
        let (skip, w) = split(&rolled, now, 90, &f, "role");
        // The events: the day the window starts in, and the open days
        // (D-025) up to today; nothing else, and no day left out.
        let mut open = vec![first.format("%Y-%m-%d").to_string()];
        open.extend(
            last.succ_opt()
                .unwrap_or(last)
                .iter_days()
                .take_while(|d| *d <= now.date_naive())
                .map(|d| d.format("%Y-%m-%d").to_string()),
        );
        assert!(skip.starts_with(" AND date IN ("), "{skip}");
        assert_eq!(named(&skip), open);
        assert!(open.len() <= 4, "{open:?}");
        // The rollup: every other day, each read once.
        let w = w.unwrap_or_default();
        let from_rollup = named(w.split(')').next().unwrap_or_default());
        assert_eq!(from_rollup.len() + open.len(), 91);
        assert!(from_rollup.iter().all(|d| !open.contains(d)));
        // A day not rolled up yet (or rolled with another map) is read
        // from its events.
        let gap = rolled[40];
        let fewer: Vec<NaiveDate> = rolled.iter().copied().filter(|d| *d != gap).collect();
        let (skip, _) = split(&fewer, now, 90, &f, "role");
        assert!(named(&skip).contains(&gap.format("%Y-%m-%d").to_string()));
        // Nothing rolled: the events alone, with no day list.
        assert_eq!(split(&[], now, 90, &f, "role"), (String::new(), None));
    }

    /// Whole days of UTC come from the daily tables, the first one too.
    #[test]
    fn a_span_that_starts_at_midnight_reads_its_first_day_from_the_rollup() {
        let noon = day("2026-03-31").and_hms_opt(12, 0, 0).unwrap_or_default();
        let now = noon.and_utc();
        let rolled: Vec<NaiveDate> = day("2026-03-01").iter_days().take(29).collect();
        let f = Filters::default();
        let midnight = 12 * 3_600;
        let events = |start: i64, end: i64| {
            let span = Span { start, end };
            split_span(&rolled, now, span, &f, "role").0
        };
        let week = 7 * 86_400 + midnight;
        // From the 24th to the end of the 30th: only the last day, not
        // closed yet, is left. The 31st starts where the span ends.
        assert_eq!(named(&events(week, midnight)), ["2026-03-30"]);
        // A second later, the 24th is not whole.
        let later = named(&events(week - 1, midnight));
        assert_eq!(later, ["2026-03-24", "2026-03-30"]);
        // Nor is the 31st, when the span ends a second after midnight.
        let longer = named(&events(week, midnight - 1));
        assert_eq!(longer, ["2026-03-30", "2026-03-31"]);
        // Every day of the span is rolled up: no events at all.
        assert_eq!(events(week, midnight + 86_400), " AND false");
    }

    #[test]
    fn only_zones_on_utc_midnight_share_the_rollup_days() {
        let (from, to) = (day("2026-01-05"), day("2026-01-20"));
        assert!(utc_days("UTC", from, to));
        // London is on UTC in winter, not across the spring change.
        assert!(utc_days("Europe/London", from, to));
        assert!(!utc_days(
            "Europe/London",
            day("2026-03-20"),
            day("2026-04-02")
        ));
        assert!(!utc_days("Europe/Paris", from, to));
        assert!(!utc_days("not a zone", from, to));
    }

    /// What [`on_local_days`] rests on (D-262). It is a property of the
    /// zones' rules, which change with `chrono-tz`: a day an hour short that
    /// starts just after a UTC midnight, or a clock set back over a midnight
    /// already passed, would break it.
    #[test]
    fn a_utc_day_touches_at_most_two_days_of_any_zone_one_after_the_other() {
        let (from, to) = (day("2025-01-01"), day("2029-01-01"));
        let days: Vec<NaiveDate> = from.iter_days().take_while(|d| *d < to).collect();
        let midnight = |d: NaiveDate| d.and_time(chrono::NaiveTime::MIN);
        for zone in &chrono_tz::TZ_VARIANTS {
            let offsets: Vec<_> = days
                .iter()
                .map(|d| zone.offset_from_utc_datetime(&midnight(*d)).fix())
                .collect();
            // Where the offset stays the same, 24 hours are two days at
            // most. Where the clock changes, look at every minute.
            for i in (1..days.len()).filter(|i| offsets[*i] != offsets[i - 1]) {
                let changed = days[i - 1];
                let mut local: Vec<NaiveDate> = (0..24 * 60)
                    .map(|m| midnight(changed) + Duration::minutes(m))
                    .map(|t| zone.from_utc_datetime(&t).date_naive())
                    .collect();
                local.dedup();
                assert!(
                    local.len() <= 2 && local.is_sorted(),
                    "{zone}, {changed}: {local:?}"
                );
            }
        }
    }

    /// A query is at most 20,000 characters, and a large map's expression
    /// takes most of them (#1184). In every zone the rows are written once,
    /// and over the longest range they leave the map as much as the other
    /// reads do.
    #[test]
    fn the_rows_are_written_once_and_leave_room_for_a_large_map() {
        let now = day("2026-12-29").and_time(chrono::NaiveTime::MIN).and_utc();
        let days = crate::board_range::MAX_RANGE_DAYS;
        let first = (now - Duration::days(days)).date_naive();
        let last = openlens_query::last_closed(now);
        let people = People {
            src: "(SELECT the_map FROM events) AS events",
            role: "role".into(),
            task: "feature IS NOT NULL",
            rolled: first.iter_days().take_while(|d| *d <= last).collect(),
            now,
        };
        for tz in ["UTC", "Europe/Paris", "America/Argentina/ComodRivadavia"] {
            let f = Filters {
                tz: tz.into(),
                role: Some("staff".into()),
                release: Some("v2".into()),
                ..Filters::default()
            };
            let sql = people.days_in(&f, Span::days(days), true).unwrap();
            assert_eq!(sql.matches(people.src).count(), 1, "{tz}: {sql}");
            assert_eq!(sql.matches("FROM person_day").count(), 1, "{tz}: {sql}");
            // 500 are for the block that reads these rows.
            assert!(
                sql.len() + crate::whole::MAX_KEYS <= 20_000 - 500,
                "{tz}: {} characters",
                sql.len()
            );
        }
    }
}
