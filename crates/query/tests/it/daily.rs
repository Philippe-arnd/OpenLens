//! People counted over several days, with and without users measured
//! anonymously (#1234, D-322).

use std::sync::Arc;

use openlens_query::{IdentityRows, IdentitySource, Limits, QueryEngine};

use super::*;

const A: &str = "0123456789abcdef0123";
const B: &str = "abcdefabcdefabcdefab";

/// The people of 3 days ago, yesterday and today: `ada` on all three,
/// somebody who comes today as a visitor then signs in anonymously, and
/// somebody anonymous yesterday.
fn stored() -> (tempfile::TempDir, i64) {
    let dir = tempfile::tempdir().unwrap();
    let (mut w, _) = Writer::open(dir.path(), FlushPolicy::default()).unwrap();
    let rows: Vec<Event> = [
        ("ada".to_owned(), 3),
        ("ada".to_owned(), 1),
        ("ada".to_owned(), 0),
        (format!("ck_{A}"), 0),
        (format!("cku_{A}"), 0),
        (format!("cku_{B}"), 1),
    ]
    .into_iter()
    .map(|(id, days)| Event {
        distinct_id: id,
        ..ev("a", "member", days)
    })
    .collect();
    w.append(&rows).unwrap();
    w.flush().unwrap();
    (dir, rows[0].timestamp.timestamp())
}

/// An engine whose project `a` identified `ada`, and received its first
/// anonymous user at `since`.
fn engine(dir: &tempfile::TempDir, since: Option<i64>) -> QueryEngine {
    let rows = IdentityRows {
        persons: vec![openlens_query::PersonRow {
            person: "ada".into(),
            first_seen: 0,
            internal: false,
            signed_up: None,
        }],
        anonymous_since: since,
        ..IdentityRows::default()
    };
    let source = IdentitySource(Arc::new(move |_: &str| Ok(Some(rows.clone()))));
    QueryEngine::new(dir.path(), Limits::default()).with_identity(source)
}

/// A query with the functions, and what it was without them.
const NEW: &str = "SELECT per_day(count(DISTINCT on_day(distinct_id, timestamp)), 345600, 0) AS n \
                   FROM events";
const OLD: &str = "SELECT count(DISTINCT distinct_id) AS n FROM events";

#[tokio::test]
async fn several_days_are_an_average_only_with_anonymous_users() {
    let (dir, since) = stored();
    let n = async |q: &QueryEngine, sql: &str| q.sql("a", sql).await.unwrap().rows[0]["n"].as_i64();
    let without = engine(&dir, None);
    assert_eq!(n(&without, NEW).await, Some(4), "each id once");
    // Six ids on their days, two of them the same person: 5 over 4 days.
    let with = engine(&dir, Some(since));
    assert_eq!(n(&with, NEW).await, Some(1));
    let days = "SELECT count(DISTINCT on_day(distinct_id, timestamp)) AS n FROM events";
    assert_eq!(n(&with, days).await, Some(5));
    assert_eq!(n(&with, OLD).await, Some(4), "other queries stay");
}

/// A project without anonymous users pays nothing: its query is planned as
/// if it were written without the functions.
#[tokio::test]
async fn without_anonymous_users_the_query_is_the_same() {
    let (dir, since) = stored();
    let plans = async |q: &QueryEngine, sql: &str| {
        let r = q.sql("a", &format!("EXPLAIN {sql}")).await.unwrap();
        let plan = |r: &serde_json::Map<String, serde_json::Value>| r["plan"].to_string();
        r.rows.iter().map(plan).collect::<Vec<_>>()
    };
    let without = engine(&dir, None);
    let old = plans(&without, OLD).await;
    assert!(!old.is_empty());
    assert_eq!(plans(&without, NEW).await, old);
    let with = engine(&dir, Some(since));
    assert_ne!(plans(&with, NEW).await, old);
}

/// The limit of 5 people of the aggregate-only SQL over several days
/// (D-369): somebody with a daily id is one person, not one per day.
#[tokio::test]
async fn aggregate_sql_counts_a_daily_id_once_over_the_days() {
    let dir = tempfile::tempdir().unwrap();
    let (mut w, _) = Writer::open(dir.path(), FlushPolicy::default()).unwrap();
    let mut rows = Vec::new();
    let mut add = |feature: &str, id: String, day: i64| {
        rows.push(Event {
            uuid: format!("{feature}-{id}-{day}"),
            distinct_id: id,
            feature: Some(feature.into()),
            ..ev("a", "member", day)
        });
    };
    for day in 0..6_i64 {
        add("one", format!("ck_{day:020x}"), day);
        for n in 0..5_i64 {
            add("five", format!("ck_{:020x}", 100 + day * 10 + n), day);
        }
        // Two people a day, with three who are the same every day.
        for n in 0..2_i64 {
            add("mixed", format!("cku_{:020x}", 1_000 + day * 10 + n), day);
        }
        for n in 0..3 {
            add("mixed", format!("person-{n}"), day);
        }
    }
    // One day: three visitors, who then sign in, are three people.
    for n in 0..3_i64 {
        add("signed", format!("ck_{:020x}", 5_000 + n), 0);
        add("signed", format!("cku_{:020x}", 5_000 + n), 0);
    }
    w.append(&rows).unwrap();
    w.flush().unwrap();
    let q = QueryEngine::new(dir.path(), Limits::default());
    let ask = async |sql: &str| {
        let r = q.sql_aggregate("a", "events", b"project key", sql).await;
        serde_json::to_value(r.unwrap().rows).unwrap()
    };

    assert_eq!(
        ask("SELECT feature, count(DISTINCT user_key) AS n FROM events GROUP BY 1 ORDER BY 1")
            .await,
        serde_json::json!([{"feature": "five", "n": 30}, {"feature": "mixed", "n": 15}])
    );
    // What a `FILTER` keeps follows the same rule, and nobody is shown.
    assert_eq!(
        ask("SELECT count(*) FILTER (WHERE feature = 'one') AS n FROM events").await,
        serde_json::json!([])
    );
    assert_eq!(
        ask("SELECT count(*) FILTER (WHERE feature = 'five') AS n, \
             count(*) FILTER (WHERE feature = 'none') AS none FROM events")
        .await,
        serde_json::json!([{"n": 30, "none": 0}])
    );
}
