//! SQL that a caller wrote is refused when it has more operators, `UNION`s or
//! tables than the server takes, however it is cut or ends.

use super::*;

/// `start`, then as many `part` as a query has room for.
fn long(start: &str, part: &str) -> String {
    let room = 19_900 - start.len();
    format!("{start}{}", part.repeat(room / part.len()))
}

#[tokio::test]
async fn a_long_chain_is_refused_and_a_short_one_answers() {
    let (_d, q) = seeded();
    let cold = q.cold();
    let events = "SELECT count(*) AS n FROM events";
    for (sql, why) in [
        (long("SELECT 1", "+1"), "write `x IN"),
        (
            long(&format!("{events} WHERE 1=1"), " OR 1=1"),
            "write `x IN",
        ),
        (long("SELECT 1", "::int"), "too many operators"),
        (long("SELECT 1", " IS NULL"), "too many operators"),
        (long("SELECT make_array(1)", "[1]"), "too many `[`"),
        (long("SELECT NULL::int", "[]"), "too many `[`"),
        (long("SELECT 1", " UNION ALL SELECT 1"), "too many UNIONs"),
        (long("SELECT 1 AS n", " |> WHERE true"), "too many UNIONs"),
        (long(events, ", events"), "too many tables"),
        (long("SELECT *", ", *") + " FROM events", "too many `*`"),
        (
            long("SELECT e.*", ", e.*") + " FROM events e",
            "too many `*`",
        ),
        (long(events, " NATURAL JOIN events"), "too many tables"),
        (long("", "EXPLAIN ") + "SELECT 1", "only a SELECT"),
        (long("EXPLAIN SELECT 1", "+1"), "too many operators"),
        // Read as far as its end, which is wrong.
        (long("SELECT 1", "+1") + " FROM", "Expected"),
    ] {
        let said = cold.sql("a", &sql).await.unwrap_err().to_string();
        assert!(said.contains(why), "{}: {said}", &sql[..60]);
    }

    let all = format!("{events} WHERE role = 'x'{}", " OR role <> 'x'".repeat(150));
    assert_eq!(cold.sql("a", &all).await.unwrap().rows.len(), 1);
    let casts = format!("SELECT 1{} AS n", "::text::int".repeat(95));
    assert_eq!(cold.sql("a", &casts).await.unwrap().rows[0]["n"], 1);
    let unions = format!("SELECT 1 AS n{}", " UNION ALL SELECT 1".repeat(99));
    assert_eq!(cold.sql("a", &unions).await.unwrap().rows.len(), 100);
}

/// `WITH` parts that read each other: `first`, then `more` of them, each made
/// by `next` from the name of the one before.
fn chain(first: &str, more: usize, next: impl Fn(&str) -> String) -> String {
    let mut parts = vec![format!("t0 AS ({first})")];
    for i in 1..=more {
        parts.push(format!("t{i} AS ({})", next(&format!("t{}", i - 1))));
    }
    format!(
        "WITH {} SELECT count(*) AS n FROM t{more}",
        parts.join(", ")
    )
}

#[tokio::test]
async fn a_part_of_a_query_counts_each_time_it_is_read() {
    let (_d, q) = seeded();
    let cold = q.cold();
    let twice = |t: &str| format!("SELECT a.n FROM {t} a, {t} b");
    let doubled = |t: &str| format!("SELECT n+n AS n FROM {t} WHERE n > 0");
    // Each column is short enough, and what is asked of the last one is not.
    let used = format!("coalesce(x{})", ", x".repeat(200));
    let tripled = |end: &str| {
        let last = chain("SELECT 1 AS n, 1 AS x", 8, |t| {
            format!("SELECT x+x+x AS x FROM {t}")
        });
        last + end
    };
    let nested =
        |start: &str, end: &str| format!("SELECT {}1 1{}", start.repeat(40), end.repeat(40));
    for (sql, why) in [
        (chain("SELECT 1 AS n", 40, twice), "too many tables"),
        (
            chain("SELECT 1 AS n FROM events", 40, twice).to_uppercase(),
            "too many tables",
        ),
        (
            chain("SELECT 1 AS n", 40, doubled),
            "made of too many others",
        ),
        (
            chain("SELECT 1 AS n", 40, |t| {
                format!("SELECT * FROM (SELECT n+n FROM {t}) AS u(n)")
            }),
            "made of too many others",
        ),
        (
            tripled(&format!(" WHERE {used} = 1")),
            "made of too many others",
        ),
        (
            tripled(&format!(" GROUP BY {used}")),
            "made of too many others",
        ),
        (
            tripled(&format!(" JOIN t0 ON {used} = t0.n")),
            "made of too many others",
        ),
        (nested("INTERVAL ", ""), "too many calls"),
        (nested("INTERVAL (", ")"), "too many calls"),
        (nested("FLOOR(", ")"), "too many calls"),
        (nested("CAST(abs(", "))"), "too many calls"),
    ] {
        let said = cold.sql("a", &sql).await.unwrap_err().to_string();
        assert!(said.contains(why), "{}: {said}", &sql[..60]);
    }

    // Steps that each read the one before and the first one.
    let steps = |t: &str| format!("SELECT a.n, a.n + b.n AS m FROM {t} a JOIN t0 b ON a.n = b.n");
    let long = chain("SELECT 1 AS n", 20, steps);
    assert_eq!(cold.sql("a", &long).await.unwrap().rows[0]["n"], 1);
    let days = format!(
        "SELECT count(*) AS n FROM events WHERE {}",
        ["timestamp > now() - INTERVAL '7 days'"; 20].join(" OR ")
    );
    assert_eq!(cold.sql("a", &days).await.unwrap().rows.len(), 1);
    let calls =
        "SELECT floor(extract(epoch FROM cast(substr('2026-01-01x', 1, 10) AS timestamp))) AS n";
    assert_eq!(cold.sql("a", calls).await.unwrap().rows.len(), 1);
}

/// The server's own queries are as long as the feature map asks for.
#[tokio::test]
async fn the_queries_of_the_server_are_not_counted() {
    let (_d, q) = seeded();
    let ours = format!("SELECT 1{} AS n", "+1".repeat(300));
    assert_eq!(q.sql("a", &ours).await.unwrap().rows[0]["n"], 301);
}
