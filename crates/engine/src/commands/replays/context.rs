//! What a page of `replays.list` says of its sessions beside their moments
//! (#1389): the browser, the features each one used, and how it ended for
//! the features that have a success event.
//!
//! One read serves the whole page, held to its sessions and to the days they
//! lasted. It reads events and not `session_feature_day`: the browser and
//! the moment of a success are in no daily table.

use std::collections::{BTreeMap, BTreeSet, HashMap};

use chrono::{DateTime, Duration, NaiveDate, Utc};
use openlens_featuremap::FeatureMap;
use openlens_query::QueryEngine;
use openlens_replay::Summary;
use serde::Serialize;

use crate::frictions::derive::SETTLE_MINUTES;
use crate::whole::{ASK, among, cut};
use crate::{INTERACTION, Result, bind, int, text};

/// Features given of one session, at most.
const MAX_USED: usize = 20;
/// A success told by the app's server, which knows no session, is one of the
/// session that ended less than this before (a task lasts 30 minutes at
/// most, docs/kpis.md).
const TASK_MS: i64 = 30 * 60 * 1000;
/// Sessions whose environment one query looks up: their ids stay well under
/// the 20,000 characters of a query.
const ID_BATCH: usize = 200;

/// How a session ended for a feature with a success event.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum End {
    /// Its success event came, and no error before it.
    Finished,
    /// It came after an error of the session.
    FinishedAfterError,
    /// It did not come.
    NotFinished,
}

/// A feature a session used.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct Used {
    /// Its key.
    pub feature: String,
    /// Its name in the map.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub name: Option<String>,
    /// How it ended. Absent for a feature without a success event, for a
    /// session under way, and when not every event could be read.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub end: Option<End>,
}

/// What is said of one session.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub(super) struct Around {
    /// The browser its page views name.
    pub browser: Option<String>,
    /// The features it used, in the order it came to them.
    pub used: Vec<Used>,
}

/// The UTC days a recording may have events on: a clock that is off, or a
/// chunk that came late, moves them a little.
fn days_of(s: &Summary) -> impl Iterator<Item = NaiveDate> + use<> {
    let (from, to) = (
        (s.started - Duration::hours(1)).date_naive(),
        (s.updated + Duration::hours(1)).date_naive(),
    );
    from.iter_days().take_while(move |d| *d <= to)
}

fn quoted(days: &BTreeSet<NaiveDate>) -> String {
    let days: Vec<String> = days.iter().map(|d| format!("'{d}'")).collect();
    days.join(", ")
}

/// Session ids as literals: a recording's id is `[A-Za-z0-9_-]{1,64}`.
fn literals<'a>(ids: impl Iterator<Item = &'a str>) -> String {
    let ids: Vec<String> = ids
        .filter(|s| openlens_replay::valid_id(s))
        .map(|s| format!("'{s}'"))
        .collect();
    ids.join(", ")
}

/// What the rows say of one session, before it is put in words.
#[derive(Default)]
struct Seen {
    browser: Option<String>,
    /// Each feature used, with when it was first.
    used: BTreeMap<String, i64>,
    /// The first of each success event.
    done: HashMap<String, i64>,
    first_error: Option<i64>,
}

fn earliest(slot: &mut Option<i64>, at: i64) {
    *slot = Some(slot.map_or(at, |t| t.min(at)));
}

/// What is said of each of `sessions`, given with its person, by session id.
/// One query, whatever their number.
///
/// # Errors
/// When the events cannot be read.
pub(super) async fn read(
    q: &QueryEngine,
    project: &str,
    map: Option<&FeatureMap>,
    sessions: &[(&Summary, String)],
    now: DateTime<Utc>,
) -> Result<HashMap<String, Around>> {
    let ids = literals(sessions.iter().map(|(s, _)| s.session_id.as_str()));
    if ids.is_empty() {
        return Ok(HashMap::new());
    }
    let successes: BTreeMap<&str, &str> = map
        .iter()
        .flat_map(|m| &m.features)
        .filter_map(|f| Some((f.key.as_str(), f.success.as_deref()?)))
        .collect();
    let mut params = openlens_sqlgen::Params::new();
    let mut names = Vec::new();
    for event in successes.values().collect::<BTreeSet<_>>() {
        names.push(bind(&mut params, event)?);
    }
    let is_done = if names.is_empty() {
        "false".to_owned()
    } else {
        format!("event IN ({})", names.join(", "))
    };
    let people: BTreeSet<&str> = sessions.iter().map(|(_, who)| who.as_str()).collect();
    let people: Vec<&str> = people.into_iter().collect();
    let theirs = among(&mut params, "distinct_id", &people);
    let days: BTreeSet<NaiveDate> = sessions.iter().flat_map(|(s, _)| days_of(s)).collect();
    let ms = "CAST(date_part('epoch', timestamp) * 1000 AS BIGINT)";
    let sql = format!(
        "SELECT session_id, person, feature, done, told, max(browser) AS browser, \
           max(used) AS used, min(ms) AS first_ms, \
           min(CASE WHEN bad THEN ms END) AS bad_ms, count(CASE WHEN bad THEN ms END) AS bad \
         FROM (SELECT session_id, feature, {ms} AS ms, \
             CASE WHEN session_id IS NULL THEN distinct_id END AS person, \
             CASE WHEN {is_done} THEN event END AS done, \
             CASE WHEN session_id IS NULL THEN {ms} END AS told, \
             CASE WHEN event = '$pageview' THEN \
               regexp_match(properties, '\"\\$browser\":\"([A-Za-z ]{{1,40}})\"')[1] END AS browser, \
             CASE WHEN {INTERACTION} THEN 1 ELSE 0 END AS used, \
             (event = '$error' OR (event = '$request_failed' AND NOT {interrupted})) AS bad \
           FROM {src} WHERE date IN ({days}) \
             AND (session_id IN ({ids}) OR (session_id IS NULL AND {is_done} AND {theirs}))) e \
         GROUP BY session_id, person, feature, done, told \
         ORDER BY session_id NULLS LAST, told LIMIT {ASK}",
        interrupted = crate::errors::INTERRUPTED,
        src = crate::source(map),
        days = quoted(&days),
    );
    let r = q.with_params(&params).sql(project, &sql).await?;
    let partial = cut(&r);
    let mut seen: HashMap<String, Seen> = HashMap::new();
    // What the server told of a person: the event, and when.
    let mut told: HashMap<String, Vec<(String, i64)>> = HashMap::new();
    for row in &r.rows {
        let (at, done) = (int(row, "first_ms"), text(row, "done"));
        let Some(session) = text(row, "session_id") else {
            if let (Some(who), Some(event)) = (text(row, "person"), done) {
                told.entry(who).or_default().push((event, at));
            }
            continue;
        };
        let s = seen.entry(session).or_default();
        s.browser = s.browser.take().max(text(row, "browser"));
        if int(row, "bad") > 0 {
            earliest(&mut s.first_error, int(row, "bad_ms"));
        }
        if let Some(event) = done {
            let first = s.done.entry(event).or_insert(at);
            *first = (*first).min(at);
        }
        if let Some(feature) = text(row, "feature").filter(|_| int(row, "used") > 0) {
            let first = s.used.entry(feature).or_insert(at);
            *first = (*first).min(at);
        }
    }
    let name = |key: &str| {
        let f = map.iter().flat_map(|m| &m.features).find(|f| f.key == key);
        f.map(|f| f.name.clone())
    };
    let mut out = HashMap::new();
    for (summary, who) in sessions {
        let Some(s) = seen.remove(&summary.session_id) else {
            continue;
        };
        let (from, to) = (
            summary.started.timestamp_millis() - 60_000,
            summary.updated.timestamp_millis() + TASK_MS,
        );
        let under_way = now - summary.updated < Duration::minutes(SETTLE_MINUTES);
        let end = |key: &str| {
            let event = *successes.get(key)?;
            let theirs = told.get(who).into_iter().flatten();
            let first = theirs
                .filter(|(e, at)| e == event && (from..=to).contains(at))
                .map(|(_, at)| *at)
                .chain(s.done.get(event).copied())
                .min();
            match first {
                Some(at) if s.first_error.is_some_and(|e| e < at) => Some(End::FinishedAfterError),
                Some(_) => Some(End::Finished),
                None => (!under_way && !partial).then_some(End::NotFinished),
            }
        };
        let mut used: Vec<(&String, &i64)> = s.used.iter().collect();
        used.sort_by_key(|(_, at)| **at);
        let used = used
            .into_iter()
            .take(MAX_USED)
            .map(|(key, _)| Used {
                feature: key.clone(),
                name: name(key),
                end: end(key),
            })
            .collect();
        out.insert(
            summary.session_id.clone(),
            Around {
                browser: s.browser.clone(),
                used,
            },
        );
    }
    Ok(out)
}

/// Those of `list` (newest first) with an event in `environment`: a recording
/// does not hold its own. The days that are over come from `session_day`,
/// whatever the map they were made with, the others from the events.
///
/// # Errors
/// A value that is no environment, or a failed query.
pub(super) async fn in_environment(
    q: &QueryEngine,
    project: &str,
    environment: &str,
    list: &[Summary],
    now: DateTime<Utc>,
) -> Result<BTreeSet<String>> {
    let mut out = BTreeSet::new();
    let Some(since) = list.iter().flat_map(days_of).min() else {
        return Ok(out);
    };
    let last = openlens_query::last_closed(now);
    let sql = format!(
        "SELECT DISTINCT date FROM session_day WHERE date >= '{since}' AND date <= '{last}'"
    );
    let closed: BTreeSet<NaiveDate> = q
        .sql(project, &sql)
        .await?
        .rows
        .iter()
        .filter_map(|r| NaiveDate::parse_from_str(&text(r, "date")?, "%Y-%m-%d").ok())
        .collect();
    let mut params = openlens_sqlgen::Params::new();
    let env = bind(&mut params, environment)?;
    let q = q.with_params(&params);
    // Each batch is of neighbours in time: it reads their few days only.
    for batch in list.chunks(ID_BATCH) {
        let days: BTreeSet<NaiveDate> = batch.iter().flat_map(days_of).collect();
        let (over, open): (BTreeSet<_>, BTreeSet<_>) =
            days.into_iter().partition(|d| closed.contains(d));
        let of = |table: &str, days: &BTreeSet<NaiveDate>| {
            (!days.is_empty()).then(|| {
                format!(
                    "SELECT session_id FROM {table} WHERE date IN ({}) AND environment = {env}",
                    quoted(days)
                )
            })
        };
        let from: Vec<String> = [of("events", &open), of("session_day", &over)]
            .into_iter()
            .flatten()
            .collect();
        let sql = format!(
            "SELECT DISTINCT session_id FROM ({}) s WHERE session_id IN ({})",
            from.join(" UNION ALL "),
            literals(batch.iter().map(|s| s.session_id.as_str()))
        );
        let rows = q.sql(project, &sql).await?.rows;
        out.extend(rows.iter().filter_map(|r| text(r, "session_id")));
    }
    Ok(out)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::whole::tests::{engine, event};
    use openlens_event::Event;

    const MAP: &str = "features:\n  - key: share\n    name: Share\n    success: shared\n    entry: {routes: ['/share']}\n  - key: read\n    name: Read\n    entry: {routes: ['/read']}\n";

    fn map() -> FeatureMap {
        openlens_featuremap::parse(MAP).map.unwrap()
    }

    /// The recording of the session `id` of `who`, over for `mins` minutes;
    /// the events of [`on`] are an hour old.
    fn summary(id: &str, who: &str, mins: i64) -> Summary {
        Summary {
            session_id: id.into(),
            distinct_id: who.into(),
            started: Utc::now() - Duration::hours(1),
            updated: Utc::now() - Duration::minutes(mins),
            chunks: 1,
            bytes: 1,
            active_secs: None,
        }
    }

    fn on(who: &str, session: Option<&str>, name: &str, path: &str, secs: i64) -> Event {
        let mut e = event(who, session.unwrap_or("none"), name);
        e.uuid = format!("{}-{path}-{secs}", e.uuid);
        e.session_id = session.map(str::to_owned);
        e.path = Some(path.into());
        e.timestamp += Duration::seconds(secs);
        e
    }

    fn ends(a: &HashMap<String, Around>, session: &str) -> Vec<(String, Option<End>)> {
        let used = a.get(session).map(|a| a.used.clone()).unwrap_or_default();
        used.into_iter().map(|u| (u.feature, u.end)).collect()
    }

    #[tokio::test]
    async fn a_session_says_what_it_used_and_how_it_ended() {
        let mut all = Vec::new();
        for who in ["done", "after", "told", "left", "now"] {
            all.push(on(who, Some(who), "$pageview", "/read", 0));
            all.push(on(who, Some(who), "$pageview", "/share", 5));
        }
        all[0].properties = r#"{"$browser":"Firefox"}"#.into();
        all.push(on("done", Some("done"), "shared", "/share", 10));
        // An error after the success changes nothing.
        all.push(on("done", Some("done"), "$error", "/share", 20));
        all.push(on("after", Some("after"), "$error", "/read", 7));
        all.push(on("after", Some("after"), "shared", "/share", 10));
        // The app's server says it, and knows no session.
        all.push(on("told", None, "shared", "/share", 12));
        all.push(on("plain", Some("plain"), "$pageview", "/read", 0));
        let (_dir, q) = engine(&all, 1_000);
        let of = |id: &str, mins| (summary(id, id, mins), id.to_owned());
        let list = [
            of("done", 50),
            of("after", 50),
            of("told", 50),
            of("left", 50),
            of("now", 1),
            of("plain", 50),
        ];
        let list: Vec<(&Summary, String)> = list.iter().map(|(s, w)| (s, w.clone())).collect();
        let map = map();
        let reads = openlens_query::Reads::default();
        let q = q.noting(&reads);
        let read_one = read(&q, "p", Some(&map), &list[..1], Utc::now()).await;
        assert!(read_one.is_ok());
        let one = reads.take().len();
        let a = read(&q, "p", Some(&map), &list, Utc::now()).await.unwrap();
        assert_eq!(reads.take().len(), one, "no query per session");

        let read = ("read".to_owned(), None);
        let share = |end| ("share".to_owned(), end);
        assert_eq!(ends(&a, "done"), [read.clone(), share(Some(End::Finished))]);
        let after = share(Some(End::FinishedAfterError));
        assert_eq!(ends(&a, "after"), [read.clone(), after]);
        assert_eq!(ends(&a, "told"), [read.clone(), share(Some(End::Finished))]);
        let left = share(Some(End::NotFinished));
        assert_eq!(ends(&a, "left"), [read.clone(), left]);
        assert_eq!(ends(&a, "now"), [read.clone(), share(None)], "under way");
        assert_eq!(ends(&a, "plain"), [read], "no success event: no end");
        assert_eq!(a["done"].browser.as_deref(), Some("Firefox"));
        assert_eq!(a["after"].browser, None);
        assert_eq!(a["left"].used[1].name.as_deref(), Some("Share"));
    }

    #[tokio::test]
    async fn the_environment_of_a_recording_comes_from_its_events() {
        let mut staging = on("ann", Some("other"), "$pageview", "/", 0);
        staging.environment = "staging".into();
        let all = [on("ann", Some("live"), "$pageview", "/", 0), staging];
        let (_dir, q) = engine(&all, 1_000);
        let list = [
            summary("live", "ann", 50),
            summary("other", "ann", 50),
            summary("silent", "ann", 50),
        ];
        let kept = in_environment(&q, "p", "staging", &list, Utc::now()).await;
        assert_eq!(kept.unwrap().into_iter().collect::<Vec<_>>(), ["other"]);
        let none = in_environment(&q, "p", "staging", &[], Utc::now()).await;
        assert!(none.unwrap().is_empty());
    }
}
