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

/// The query with the two functions, and what it was without them.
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

/// A project without anonymous users pays nothing: the query reads the
/// columns, and groups as often, as without the functions.
#[tokio::test]
async fn without_anonymous_users_the_query_reads_the_same() {
    let (dir, since) = stored();
    let reads = async |q: &QueryEngine, sql: &str| {
        let r = q.sql("a", &format!("EXPLAIN {sql}")).await.unwrap();
        let plan = r.rows.last().unwrap()["plan"].as_str().unwrap().to_owned();
        let columns: Vec<String> = plan
            .split("projection=[")
            .skip(1)
            .filter_map(|x| Some(x.split_once(']')?.0.to_owned()))
            .collect();
        (columns, plan.matches("AggregateExec").count())
    };
    let without = engine(&dir, None);
    let old = reads(&without, OLD).await;
    assert!(!old.0.is_empty() && old.1 > 0, "{old:?}");
    assert_eq!(reads(&without, NEW).await, old);
    let with = reads(&engine(&dir, Some(since)), NEW).await;
    assert_ne!(with.0, old.0, "the time is read to know the day");
}
