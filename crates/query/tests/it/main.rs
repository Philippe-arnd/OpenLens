//! Integration tests for `openlens-query`.

// Test helpers may unwrap: a failure here is a test failure.
#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]

use chrono::{Duration, Utc};
use openlens_event::Event;
use openlens_query::{Limits, QueryEngine};
use openlens_storage::{FlushPolicy, Writer};

mod compacted;
mod daily;
mod person_day;
mod reads;
mod replaced;
mod session_day;
mod written;

fn ev(project: &str, role: &str, days_ago: i64) -> Event {
    let ts = Utc::now() - Duration::days(days_ago);
    Event {
        uuid: format!("{project}-{role}-{days_ago}-{}", rand_suffix()),
        project: project.into(),
        event: "$pageview".into(),
        distinct_id: format!("u-{role}"),
        session_id: None,
        timestamp: ts,
        received_at: ts,
        url: None,
        path: Some("/".into()),
        feature: None,
        role: Some(role.into()),
        account: None,
        plan: None,
        environment: "production".into(),
        release: None,
        flags: None,
        properties: "{}".into(),
    }
}

fn rand_suffix() -> u128 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .unwrap()
        .as_nanos()
}

fn seeded() -> (tempfile::TempDir, QueryEngine) {
    let dir = tempfile::tempdir().unwrap();
    let (mut w, _) = Writer::open(dir.path(), FlushPolicy::default()).unwrap();
    w.append(&[
        ev("a", "admin", 0),
        ev("a", "admin", 1),
        ev("a", "member", 0),
        ev("b", "admin", 0),
    ])
    .unwrap();
    w.flush().unwrap();
    let q = QueryEngine::new(dir.path(), Limits::default());
    (dir, q)
}

#[tokio::test]
async fn queries_see_only_their_own_project() {
    let (_d, q) = seeded();
    let a = q
        .sql("a", "SELECT count(*) AS n FROM events")
        .await
        .unwrap();
    let b = q
        .sql("b", "SELECT count(*) AS n FROM events")
        .await
        .unwrap();
    assert!(a.rows[0]["n"].as_i64() > b.rows[0]["n"].as_i64());
    assert_eq!(b.rows[0]["n"], 1);
}

#[tokio::test]
async fn group_by_role_and_partition_columns_work() {
    let (_d, q) = seeded();
    let r = q
        .sql("a", "SELECT role, count(*) AS n FROM events WHERE date >= '2000-01-01' GROUP BY role ORDER BY n DESC")
        .await
        .unwrap();
    assert_eq!(r.columns, ["role", "n"]);
    assert_eq!(r.rows[0]["role"], "admin");
}

#[tokio::test]
async fn writes_ddl_and_file_access_are_refused() {
    let (_d, q) = seeded();
    for sql in [
        "CREATE EXTERNAL TABLE x STORED AS CSV LOCATION '/etc/passwd'",
        "INSERT INTO events SELECT * FROM events",
        "DROP TABLE events",
        "SET datafusion.execution.batch_size = 1",
        "SELECT * FROM '/etc/passwd'",
    ] {
        assert!(q.sql("a", sql).await.is_err(), "{sql} should be refused");
    }
}

#[tokio::test]
async fn row_cap_truncates_and_says_so() {
    let (_d, _) = seeded();
    let dir = tempfile::tempdir().unwrap();
    let (mut w, _) = Writer::open(dir.path(), FlushPolicy::default()).unwrap();
    let evs: Vec<_> = (0..50).map(|i| ev("a", &format!("r{i}"), 0)).collect();
    w.append(&evs).unwrap();
    w.flush().unwrap();
    let q = QueryEngine::new(
        dir.path(),
        Limits {
            max_rows: 10,
            ..Limits::default()
        },
    );
    let r = q.sql("a", "SELECT * FROM events").await.unwrap();
    assert_eq!(r.rows.len(), 10);
    assert!(r.truncated);
}

#[tokio::test]
async fn empty_project_returns_zero_not_an_error() {
    let dir = tempfile::tempdir().unwrap();
    let q = QueryEngine::new(dir.path(), Limits::default());
    let r = q
        .sql("fresh", "SELECT count(*) AS n FROM events")
        .await
        .unwrap();
    assert_eq!(r.rows[0]["n"], 0);
}

#[tokio::test]
async fn invalid_project_ids_are_refused() {
    let dir = tempfile::tempdir().unwrap();
    let q = QueryEngine::new(dir.path(), Limits::default());
    assert!(q.sql("../x", "SELECT 1").await.is_err());
}

#[tokio::test]
async fn aliases_resolve_without_a_join_on_the_events() {
    let dir = tempfile::tempdir().unwrap();
    let (mut w, _) = Writer::open(dir.path(), FlushPolicy::default()).unwrap();
    let mut rows = Vec::new();
    for (i, who) in ["zed", "bob"].into_iter().enumerate() {
        let mut identify = ev("a", "user", 0);
        identify.uuid = format!("id-{i}");
        identify.event = "$identify".into();
        identify.distinct_id = who.into();
        identify.properties = r#"{"$anon_distinct_id":"anon-1"}"#.into();
        rows.push(identify);
    }
    let mut before = ev("a", "user", 0);
    before.distinct_id = "anon-1".into();
    rows.push(before);
    w.append(&rows).unwrap();
    w.flush().unwrap();
    let q = QueryEngine::new(dir.path(), Limits::default());

    // An anonymous id identified as several users goes to the smallest.
    let r = q
        .sql(
            "a",
            "SELECT count(*) AS n FROM events WHERE distinct_id = 'bob'",
        )
        .await
        .unwrap();
    assert_eq!(r.rows[0]["n"].as_i64().unwrap(), 2);

    let plan = q.sql("a", "EXPLAIN SELECT * FROM events").await.unwrap();
    let text = serde_json::to_string(&plan.rows).unwrap();
    assert!(!text.contains("HashJoin"), "{text}");
}

#[tokio::test]
async fn anonymous_events_before_identify_belong_to_the_user() {
    let dir = tempfile::tempdir().unwrap();
    let (mut w, _) = Writer::open(dir.path(), FlushPolicy::default()).unwrap();
    let mut before = ev("a", "user", 0);
    before.distinct_id = "anon-1".into();
    let mut identify = ev("a", "user", 0);
    identify.event = "$identify".into();
    identify.distinct_id = "alice".into();
    identify.properties = r#"{"$anon_distinct_id":"anon-1","$lib":"web"}"#.into();
    let mut after = ev("a", "user", 0);
    after.distinct_id = "alice".into();
    let mut stranger = ev("a", "user", 0);
    stranger.distinct_id = "anon-2".into();
    w.append(&[before, identify, after, stranger]).unwrap();
    w.flush().unwrap();
    let q = QueryEngine::new(dir.path(), Limits::default());

    let r = q
        .sql("a", "SELECT distinct_id, count(*) AS n FROM events GROUP BY distinct_id ORDER BY distinct_id")
        .await
        .unwrap();
    let got: Vec<(String, i64)> = r
        .rows
        .iter()
        .map(|row| {
            (
                row["distinct_id"].as_str().unwrap().to_owned(),
                row["n"].as_i64().unwrap(),
            )
        })
        .collect();
    assert_eq!(got, vec![("alice".into(), 3), ("anon-2".into(), 1)]);

    // The stored ids stay available, and the date column survives the view.
    let raw = q
        .sql(
            "a",
            "SELECT count(DISTINCT distinct_id) AS n FROM raw_events",
        )
        .await
        .unwrap();
    assert_eq!(raw.rows[0]["n"], 3);
    let persons = q.sql("a", "SELECT person FROM persons").await.unwrap();
    assert_eq!(persons.rows.len(), 1);
    assert_eq!(persons.rows[0]["person"], "alice");
    let star = q
        .sql("a", "SELECT * FROM events WHERE date >= '2000-01-01'")
        .await
        .unwrap();
    assert_eq!(star.rows.len(), 4);
    assert_eq!(star.columns.last().map(String::as_str), Some("date"));
}

/// Regression: DataFusion caches directory listings forever by default, so
/// one engine (one shared runtime) stopped seeing new segments after its
/// first query, until a restart.
#[tokio::test]
async fn new_segments_are_seen_by_the_same_engine() {
    let dir = tempfile::tempdir().unwrap();
    let (mut w, _) = Writer::open(dir.path(), FlushPolicy::default()).unwrap();
    w.append(&[ev("a", "admin", 0)]).unwrap();
    w.flush().unwrap();
    let q = QueryEngine::new(dir.path(), Limits::default());
    let count = |q: QueryEngine| async move {
        q.sql("a", "SELECT count(*) AS n FROM raw_events")
            .await
            .unwrap()
            .rows[0]["n"]
            .as_i64()
    };
    assert_eq!(count(q.clone()).await, Some(1));
    // A new segment in the same day, then one in a new day.
    w.append(&[ev("a", "member", 0)]).unwrap();
    w.flush().unwrap();
    assert_eq!(count(q.clone()).await, Some(2));
    w.append(&[ev("a", "member", 3)]).unwrap();
    w.flush().unwrap();
    assert_eq!(count(q.clone()).await, Some(3));
}

#[tokio::test]
async fn aggregate_sql_hides_people_and_small_groups() {
    let dir = tempfile::tempdir().unwrap();
    let (mut w, _) = Writer::open(dir.path(), FlushPolicy::default()).unwrap();
    let mut rows = Vec::new();
    for i in 0..6 {
        let mut e = ev("c", "member", 0);
        e.uuid = format!("c-{i}");
        e.distinct_id = format!("person-{i}");
        e.session_id = Some(format!("s-{i}"));
        e.feature = Some("export".into());
        e.url = Some("https://app.test/x".into());
        rows.push(e);
    }
    let mut lone = ev("c", "member", 0);
    lone.uuid = "c-lone".into();
    lone.distinct_id = "person-lone".into();
    lone.feature = Some("rare".into());
    rows.push(lone);
    let mut identify = ev("c", "member", 0);
    identify.uuid = "c-identify".into();
    identify.event = "$identify".into();
    identify.distinct_id = "person-0".into();
    identify.properties = r#"{"$anon_distinct_id":"anon-0"}"#.into();
    rows.push(identify);
    w.append(&rows).unwrap();
    w.flush().unwrap();
    let q = QueryEngine::new(dir.path(), Limits::default());
    let key = b"project key";

    for leak in [
        "SELECT *, count(*) OVER () FROM events LIMIT 5",
        "SELECT count(*), array_agg(person) FROM persons",
        "SELECT anon, person, count(*) FROM person_aliases GROUP BY 1, 2",
        "SELECT distinct_id, count(*) FROM events GROUP BY 1",
        "SELECT user_key FROM events",
        "SELECT count(*), (SELECT min(user_key) FROM events) FROM events",
        "SELECT count(*) FROM events UNION ALL SELECT count(*) FROM events",
        // NSEC-01: a column renamed to `user_key` under FROM must not be
        // trusted as the real pseudonym.
        "SELECT array_agg(path) FROM (SELECT path, CAST(timestamp AS VARCHAR) AS user_key \
         FROM events WHERE feature = 'rare') t",
        "SELECT array_agg(path) FROM (SELECT path, session_key AS user_key FROM events \
         WHERE feature = 'rare') t",
        // NSEC-01: the real pseudonym must not be listed out either.
        "SELECT role, array_agg(DISTINCT user_key) FROM events GROUP BY 1",
        "SELECT role, string_agg(user_key, ',') FROM events GROUP BY 1",
        "SELECT min(user_key) FROM events",
    ] {
        assert!(
            q.sql_aggregate("c", "events", key, leak).await.is_err(),
            "{leak}"
        );
    }
    // A group of one person is dropped, even when its key is chosen.
    let per_user = q
        .sql_aggregate(
            "c",
            "events",
            key,
            "SELECT user_key, count(*) AS n FROM events GROUP BY 1",
        )
        .await
        .unwrap();
    assert!(per_user.rows.is_empty());

    let r = q
        .sql_aggregate(
            "c",
            "events",
            key,
            "SELECT feature, count(DISTINCT user_key) AS users FROM events GROUP BY 1",
        )
        .await
        .unwrap();
    let text = serde_json::to_string(&r.rows).unwrap();
    assert!(text.contains("export"));
    assert!(!text.contains("rare") && !text.contains("person-"));
    assert_eq!(r.columns, ["feature", "users"]);

    // The feature map's projection is the `events` the query sees.
    let mapped = "(SELECT event, timestamp, path, 'mapped' AS feature, role, plan, release, \
                  environment, flags, date, distinct_id, session_id FROM events) AS events";
    let r = q
        .sql_aggregate(
            "c",
            mapped,
            key,
            "SELECT feature, count(*) AS n FROM events GROUP BY 1",
        )
        .await
        .unwrap();
    assert!(serde_json::to_string(&r.rows).unwrap().contains("mapped"));
    let full = q
        .sql_over("c", mapped, "SELECT DISTINCT feature FROM events")
        .await
        .unwrap();
    assert!(
        serde_json::to_string(&full.rows)
            .unwrap()
            .contains("mapped")
    );
}

/// Aggregate-only SQL counts people and never tells them apart (D-292):
/// what each refused form is told, and what still answers.
#[tokio::test]
async fn aggregate_sql_only_counts_the_keys_and_gives_numbers_or_times() {
    let dir = tempfile::tempdir().unwrap();
    let (mut w, _) = Writer::open(dir.path(), FlushPolicy::default()).unwrap();
    let mut rows = Vec::new();
    for i in 0..7 {
        let mut e = ev("c", "member", 0);
        e.uuid = format!("c-{i}");
        e.distinct_id = format!("person-{i}");
        e.session_id = (i > 0).then(|| format!("s-{i}"));
        e.feature = Some(if i < 6 { "export" } else { "rare" }.into());
        rows.push(e);
    }
    w.append(&rows).unwrap();
    w.flush().unwrap();
    let q = QueryEngine::new(dir.path(), Limits::default());
    let ask = async |sql: &str| q.sql_aggregate("c", "events", b"project key", sql).await;

    // The value of the row a query stops at is not in its error.
    let e = ask("SELECT sum(CAST(feature AS BIGINT)) AS n FROM events")
        .await
        .unwrap_err()
        .to_string();
    assert!(e.contains("failed on some of the rows"), "{e}");

    let (counted, subquery, value, window) = (
        "can only be counted",
        "subqueries are not allowed",
        "must give a number or a time",
        "window functions",
    );
    for (why, refused) in [
        // A key in a condition, on the rows or on the groups.
        (counted, "SELECT count(*) FROM events WHERE user_key < '8'"),
        (
            counted,
            "SELECT count(*) FROM events e WHERE e.session_key LIKE '0%'",
        ),
        (
            counted,
            "SELECT count(*) FROM events HAVING max(user_key) < '8'",
        ),
        // In the FILTER of a function, that of the count of people included.
        (
            counted,
            "SELECT count(*) FILTER (WHERE session_key = '0') FROM events",
        ),
        (
            counted,
            "SELECT count(DISTINCT user_key) FILTER (WHERE user_key < '8') FROM events",
        ),
        // In its order.
        (
            counted,
            "SELECT first_value(timestamp ORDER BY user_key) FROM events",
        ),
        (
            counted,
            "SELECT approx_percentile_cont(0.5) WITHIN GROUP (ORDER BY ascii(user_key)) FROM events",
        ),
        // In a distinct count of anything but the column.
        (
            counted,
            "SELECT count(DISTINCT concat(user_key, path)) FROM events",
        ),
        (
            counted,
            "SELECT count(DISTINCT CASE WHEN role = 'member' THEN user_key END) FROM events",
        ),
        // In the groups, under a name or not.
        (
            counted,
            "SELECT count(*) FROM events GROUP BY user_key < '8'",
        ),
        (
            counted,
            "SELECT substr(user_key, 1, 1) AS k, count(*) FROM events GROUP BY k",
        ),
        (
            counted,
            "SELECT count(*) FROM events GROUP BY ROLLUP (substr(user_key, 1, 1))",
        ),
        // Renamed first.
        (
            "no sub-query is allowed under FROM",
            "SELECT count(DISTINCT k) FROM (SELECT user_key AS k FROM events) t",
        ),
        // A subquery, wherever an expression goes.
        (
            subquery,
            "SELECT count(*) FROM events WHERE EXISTS (SELECT 1 FROM events)",
        ),
        (
            subquery,
            "SELECT count(*) FROM events WHERE path = ANY (SELECT path FROM events)",
        ),
        (
            subquery,
            "SELECT count(*) FILTER (WHERE path IN (SELECT path FROM events)) FROM events",
        ),
        (
            subquery,
            "SELECT count(*) FROM events GROUP BY path IN (SELECT path FROM events)",
        ),
        (
            subquery,
            "SELECT count(*) FROM events HAVING count(*) > (SELECT count(*) FROM events)",
        ),
        // The values of single events.
        (value, "SELECT array_agg(path) FROM events"),
        (value, "SELECT array_agg(timestamp) FROM events"),
        (value, "SELECT string_agg(path, ',') FROM events"),
        (value, "SELECT min(path) FROM events"),
        (value, "SELECT first_value(path) FROM events"),
        (
            window,
            "SELECT feature, sum(count(*)) OVER () FROM events GROUP BY feature",
        ),
    ] {
        let said = ask(refused).await.map(|r| r.rows).unwrap_err().to_string();
        assert!(said.contains(why), "{refused}: {said}");
    }

    // One row of one number.
    let number = async |sql: &str| {
        let rows = ask(sql).await.unwrap_or_else(|e| panic!("{sql}: {e}")).rows;
        rows.first().map(|r| r["n"].clone())
    };
    // The people a FILTER keeps are a group as well: too few of them are left
    // out, and nobody is a number like another.
    let of = |feature: &str, what: &str| {
        format!("SELECT {what} FILTER (WHERE feature = '{feature}') AS n FROM events")
    };
    for what in ["count(*)", "count(DISTINCT user_key)"] {
        assert_eq!(number(&of("export", what)).await, Some(6.into()), "{what}");
        assert_eq!(number(&of("rare", what)).await, None, "{what}");
        assert_eq!(number(&of("none", what)).await, Some(0.into()), "{what}");
    }
    // What the tool's description says to write.
    let day = Utc::now() - Duration::days(1);
    let documented = format!(
        "SELECT feature, count(DISTINCT user_key) AS n, count(DISTINCT session_key) AS sessions, \
         avg(length(path)) AS path_len FROM events WHERE date >= '{}' \
         GROUP BY feature HAVING count(DISTINCT user_key) > 5 ORDER BY n DESC LIMIT 20",
        day.format("%Y-%m-%d")
    );
    assert_eq!(number(&documented).await, Some(6.into()));
    let with_a_session = "SELECT count(*) AS n FROM events WHERE session_key IS NOT NULL";
    assert_eq!(number(with_a_session).await, Some(6.into()));
    for time in ["min(timestamp)", "max(date)"] {
        let said = number(&format!("SELECT {time} AS n FROM events")).await;
        assert!(said.is_some_and(|n| n.is_string()), "{time}");
    }
}

/// Rollups (#322) answer like the raw events in any time zone, people
/// merged with their anonymous visits included, and go away when someone
/// is erased.
#[tokio::test]
async fn rollups_match_raw_queries_in_every_zone() {
    use chrono::{DateTime, NaiveDate};
    let dir = tempfile::tempdir().unwrap();
    let (mut w, _) = Writer::open(dir.path(), FlushPolicy::default()).unwrap();
    let at = |s: &str| s.parse::<DateTime<Utc>>().unwrap();
    let mut evs = Vec::new();
    // Around two UTC midnights, so Paris (+1) and Kolkata (+5:30) days
    // cut the UTC days in other places.
    let times = [
        "2026-03-01T17:20:00Z",
        "2026-03-01T18:40:00Z",
        "2026-03-01T22:50:00Z",
        "2026-03-01T23:10:00Z",
        "2026-03-02T00:05:00Z",
        "2026-03-02T18:29:00Z",
        "2026-03-02T18:31:00Z",
        "2026-03-02T23:59:00Z",
    ];
    for (i, t) in times.iter().enumerate() {
        for (j, who) in ["anon-1", "bob", "carol"].iter().enumerate() {
            if (i + j) % 3 == 2 {
                continue;
            }
            let mut e = ev("a", if j == 1 { "admin" } else { "member" }, 0);
            e.distinct_id = (*who).into();
            e.timestamp = at(t);
            e.received_at = at(t);
            e.event = if i % 4 == 3 {
                "$error".into()
            } else {
                "$pageview".into()
            };
            e.feature = (i % 2 == 0).then(|| "billing".into());
            evs.push(e);
        }
    }
    let mut identify = ev("a", "member", 0);
    identify.event = "$identify".into();
    identify.distinct_id = "alice".into();
    identify.timestamp = at("2026-03-02T00:06:00Z");
    identify.received_at = identify.timestamp;
    identify.properties = r#"{"$anon_distinct_id":"anon-1"}"#.into();
    evs.push(identify);
    w.append(&evs).unwrap();
    w.flush().unwrap();
    let q = QueryEngine::new(dir.path(), Limits::default());

    let days = ["2026-03-01", "2026-03-02"];
    for day in days {
        let batches = q
            .rollup_day("a", day, None, &Default::default())
            .await
            .unwrap();
        let named: Vec<(&str, _)> = batches.iter().map(|(n, b)| (*n, b.clone())).collect();
        let d = NaiveDate::parse_from_str(day, "%Y-%m-%d").unwrap();
        let g = openlens_storage::rollup::erasures(dir.path(), "a");
        assert!(openlens_storage::rollup::write(dir.path(), "a", d, g, &named).unwrap());
    }

    let rows = |r: openlens_query::QueryResult| -> Vec<String> {
        r.rows
            .iter()
            .map(|row| serde_json::Value::Object(row.clone()).to_string())
            .collect()
    };
    for zone in ["UTC", "Europe/Paris", "Asia/Kolkata"] {
        let local = |col: &str| {
            format!(
                "date_trunc('day', to_local_time(arrow_cast({col}, 'Timestamp(Microsecond, Some(\"{zone}\"))')))"
            )
        };
        let raw = q
            .sql(
                "a",
                &format!(
                    "SELECT {d} AS d, count(DISTINCT distinct_id) AS dau, count(*) AS n, \
                     sum(CASE WHEN event = '$error' THEN 1 ELSE 0 END) AS errors \
                     FROM events GROUP BY 1 ORDER BY 1",
                    d = local("timestamp")
                ),
            )
            .await
            .unwrap();
        let rolled = q
            .sql(
                "a",
                &format!(
                    "SELECT {d} AS d, count(DISTINCT person) AS dau, sum(events) AS n, \
                     sum(errors) AS errors FROM person_q GROUP BY 1 ORDER BY 1",
                    d = local("bucket")
                ),
            )
            .await
            .unwrap();
        assert_eq!(rows(raw), rows(rolled), "people per day in {zone}");
        let raw = q
            .sql(
                "a",
                &format!(
                    "SELECT {d} AS d, event, feature, count(*) AS n FROM events \
                     GROUP BY 1, 2, 3 ORDER BY 1, 2, 3",
                    d = local("timestamp")
                ),
            )
            .await
            .unwrap();
        let rolled = q
            .sql(
                "a",
                &format!(
                    "SELECT {d} AS d, event, feature, sum(events) AS n FROM metric_q \
                     GROUP BY 1, 2, 3 ORDER BY 1, 2, 3",
                    d = local("bucket")
                ),
            )
            .await
            .unwrap();
        assert_eq!(rows(raw), rows(rolled), "events per day in {zone}");
    }
    // The anonymous visits count as alice's.
    let people = q
        .sql("a", "SELECT DISTINCT person FROM person_q ORDER BY person")
        .await
        .unwrap();
    assert_eq!(
        rows(people),
        [
            r#"{"person":"alice"}"#,
            r#"{"person":"bob"}"#,
            r#"{"person":"carol"}"#
        ]
    );

    // Erasing someone drops the rollups, to be rebuilt without them.
    let gone = openlens_storage::People::from([("bob".to_owned(), i64::MAX)]);
    assert!(openlens_storage::erase(dir.path(), "a", &gone).unwrap() > 0);
    let d = NaiveDate::parse_from_str(days[0], "%Y-%m-%d").unwrap();
    assert!(!openlens_storage::rollup::has(dir.path(), "a", d).unwrap());
    let empty = q
        .sql("a", "SELECT count(*) AS n FROM person_q")
        .await
        .unwrap();
    assert_eq!(empty.rows[0]["n"], 0);
}

/// The page rollups (#324) hold the click map, the hotspots and the scroll
/// depth of a day as the raw events give them.
#[tokio::test]
async fn page_rollups_match_the_raw_clicks_and_scrolls() {
    use chrono::{DateTime, NaiveDate};
    let dir = tempfile::tempdir().unwrap();
    let (mut w, _) = Writer::open(dir.path(), FlushPolicy::default()).unwrap();
    let t: DateTime<Utc> = "2026-03-01T10:00:00Z".parse().unwrap();
    let mut evs = Vec::new();
    for (i, (x, y, text, rage)) in [
        (0.10, 40, "Pay", false),
        (0.11, 45, "Pay", true),
        (0.90, 400, "Help", false),
    ]
    .iter()
    .enumerate()
    {
        let mut e = ev("a", "member", 0);
        e.event = "$click".into();
        e.timestamp = t + Duration::seconds(i as i64);
        e.received_at = e.timestamp;
        e.path = Some("/bill".into());
        e.properties =
            format!(r#"{{"$text":"{text}","$x":{x},"$y":{y},"$vw":1000,"$rage":{rage}}}"#);
        evs.push(e);
    }
    for (s, d) in [("s1", 35), ("s1", 72), ("s2", 100)] {
        let mut e = ev("a", "member", 0);
        e.event = "$scroll".into();
        e.session_id = Some(s.into());
        e.timestamp = t;
        e.received_at = t;
        e.path = Some("/bill".into());
        e.properties = format!(r#"{{"$depth":{d}}}"#);
        evs.push(e);
    }
    w.append(&evs).unwrap();
    w.flush().unwrap();
    let q = QueryEngine::new(dir.path(), Limits::default());
    let batches = q
        .rollup_day("a", "2026-03-01", None, &Default::default())
        .await
        .unwrap();
    let d = NaiveDate::parse_from_str("2026-03-01", "%Y-%m-%d").unwrap();
    let g = openlens_storage::rollup::erasures(dir.path(), "a");
    assert!(openlens_storage::rollup::write(dir.path(), "a", d, g, &batches).unwrap());

    let one = |sql: &'static str| {
        let q = q.clone();
        async move {
            let r = q.sql("a", sql).await.unwrap();
            serde_json::Value::Array(r.rows.into_iter().map(serde_json::Value::Object).collect())
                .to_string()
        }
    };
    assert_eq!(
        one("SELECT cx, cy, sum(clicks) AS n, sum(rages) AS r, sum(vw_sum) / sum(vw_n) AS vw FROM click_q GROUP BY 1, 2 ORDER BY 1, 2").await,
        r#"[{"cx":5,"cy":2,"n":2,"r":1,"vw":1000.0},{"cx":45,"cy":20,"n":1,"r":0,"vw":1000.0}]"#
    );
    assert_eq!(
        one("SELECT label, sum(clicks) AS n, sum(rages) AS r FROM label_q GROUP BY 1 ORDER BY 1")
            .await,
        r#"[{"label":"Help","n":1,"r":0},{"label":"Pay","n":2,"r":1}]"#
    );
    assert_eq!(
        one("SELECT depth, sum(sessions) AS n FROM scroll_q GROUP BY 1 ORDER BY 1").await,
        r#"[{"depth":7,"n":1},{"depth":10,"n":1}]"#
    );
}

/// #450: with identity kept at ingestion, queries read it instead of
/// scanning every `$identify`, and give the same answers as the files.
#[tokio::test]
async fn identity_kept_at_ingestion_replaces_the_scan_with_the_same_answers() {
    use openlens_query::{IdentityRows, IdentitySource};
    use std::sync::{Arc, Mutex};

    let dir = tempfile::tempdir().unwrap();
    let (mut w, _) = Writer::open(dir.path(), FlushPolicy::default()).unwrap();
    let mut rows = Vec::new();
    for (i, id) in ["anon-1", "anon-1", "alice", "anon-2"].iter().enumerate() {
        let mut e = ev("a", "user", 0);
        e.uuid = format!("e-{i}");
        e.distinct_id = (*id).into();
        rows.push(e);
    }
    let mut identify = ev("a", "user", 0);
    identify.uuid = "identify".into();
    identify.event = "$identify".into();
    identify.distinct_id = "alice".into();
    identify.properties = r#"{"$anon_distinct_id":"anon-1","$internal":true}"#.into();
    rows.push(identify);
    w.append(&rows).unwrap();
    w.flush().unwrap();

    let users = |q: QueryEngine| async move {
        let r = q
            .sql(
                "a",
                "SELECT count(DISTINCT distinct_id) AS n, \
                 count(*) FILTER (WHERE is_internal(distinct_id)) AS internal FROM events",
            )
            .await
            .unwrap();
        (r.rows[0]["n"].as_i64(), r.rows[0]["internal"].as_i64())
    };
    let files = QueryEngine::new(dir.path(), Limits::default());
    let expected = users(files.clone()).await;
    assert!(files.identity_scans() > 0);

    // The source is not ready yet (backfill running): the files are read.
    let kept: Arc<Mutex<Option<IdentityRows>>> = Arc::default();
    let k = kept.clone();
    let source = IdentitySource(Arc::new(move |_: &str| Ok(k.lock().unwrap().clone())));
    let waiting = QueryEngine::new(dir.path(), Limits::default()).with_identity(source.clone());
    assert_eq!(users(waiting.clone()).await, expected);
    assert!(waiting.identity_scans() > 0);

    // Ready: the same answers, and no scan at all.
    *kept.lock().unwrap() = Some(files.identity_from_files("a").await.unwrap());
    let ready = QueryEngine::new(dir.path(), Limits::default()).with_identity(source);
    assert_eq!(users(ready.clone()).await, expected);
    let persons = ready
        .sql("a", "SELECT person, first_seen, internal FROM persons")
        .await
        .unwrap();
    let before = files
        .sql("a", "SELECT person, first_seen, internal FROM persons")
        .await
        .unwrap();
    assert_eq!(persons.rows, before.rows);
    assert_eq!(ready.identity_scans(), 0);

    // What the source says wins over the files: an alias recorded at
    // ingestion counts even before its `$identify` reaches a file.
    kept.lock()
        .unwrap()
        .as_mut()
        .unwrap()
        .aliases
        .push(("anon-2".into(), "alice".into()));
    let later = QueryEngine::new(dir.path(), Limits::default()).with_identity(IdentitySource(
        Arc::new(move |_: &str| Ok(kept.lock().unwrap().clone())),
    ));
    let (n, _) = users(later.clone()).await;
    assert!(n < expected.0, "{n:?} vs {:?}", expected.0);
}

/// A query on a project with nothing stored (or deleted while the query
/// ran) answers empty and does not create the project's directory.
#[tokio::test]
async fn a_query_never_creates_a_project_directory() {
    let dir = tempfile::tempdir().unwrap();
    let q = QueryEngine::new(dir.path(), Limits::default());
    let r = q
        .sql("gone", "SELECT count(*) AS n FROM events")
        .await
        .unwrap();
    assert_eq!(r.rows.len(), 1);
    assert!(
        !openlens_storage::project_dir(dir.path(), "gone")
            .unwrap()
            .exists()
    );
}

/// The SDK's audience facts are columns of `events` (#951): the
/// acceptance query groups two devices apart, and `json_get_str` reads a
/// property the view has no column for.
#[tokio::test]
async fn audience_columns_group_page_views_by_device() {
    let dir = tempfile::tempdir().unwrap();
    let (mut w, _) = Writer::open(dir.path(), FlushPolicy::default()).unwrap();
    let with = |role: &str, event: &str, props: &str| Event {
        event: event.into(),
        properties: props.into(),
        ..ev("a", role, 0)
    };
    w.append(&[
        with(
            "p",
            "$pageview",
            r#"{"$country":"FR","$device":"phone","$os":"iOS","$sw":390,"$plan_tier":"pro"}"#,
        ),
        with(
            "p",
            "$pageview",
            r#"{"$country":"FR","$device":"phone","$os":"iOS"}"#,
        ),
        with(
            "d",
            "$pageview",
            r#"{"$country":"DE","$device":"desktop","$os":"Windows","$sw":1920}"#,
        ),
        with("d", "signup", r#"{"$device":"desktop"}"#),
    ])
    .unwrap();
    w.flush().unwrap();
    let q = QueryEngine::new(dir.path(), Limits::default());
    let r = q
        .sql(
            "a",
            "select device, os, country, count(*) AS n from events group by 1,2,3",
        )
        .await
        .unwrap();
    let devices: std::collections::BTreeSet<_> = r
        .rows
        .iter()
        .filter_map(|row| row.get("device").and_then(|v| v.as_str()))
        .collect();
    assert!(devices.contains("phone") && devices.contains("desktop"));
    let phone = r
        .rows
        .iter()
        .find(|row| row.get("device").is_some_and(|v| v == "phone"))
        .unwrap();
    let desktop = r
        .rows
        .iter()
        .find(|row| row.get("device").is_some_and(|v| v == "desktop"))
        .unwrap();
    assert!(phone["n"].as_i64() > desktop["n"].as_i64());
    assert_ne!(phone["country"], desktop["country"]);
    // Only page views carry the facts: the custom event reads NULL (a
    // NULL is left out of its row).
    assert!(
        r.rows
            .iter()
            .any(|row| row.get("device").is_none_or(|v| v.is_null()))
    );

    let r = q
        .sql(
            "a",
            "SELECT max(screen_width) AS wide, min(screen_width) AS narrow, \
             count(json_get_str(properties, '$plan_tier')) AS tiers FROM events",
        )
        .await
        .unwrap();
    assert!(r.rows[0]["wide"].as_i64() > r.rows[0]["narrow"].as_i64());
    assert_eq!(r.rows[0]["tiers"], 1);
}
