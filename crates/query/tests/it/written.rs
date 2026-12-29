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

/// The server's own queries are as long as the feature map asks for.
#[tokio::test]
async fn the_queries_of_the_server_are_not_counted() {
    let (_d, q) = seeded();
    let ours = format!("SELECT 1{} AS n", "+1".repeat(300));
    assert_eq!(q.sql("a", &ours).await.unwrap().rows[0]["n"], 301);
}
