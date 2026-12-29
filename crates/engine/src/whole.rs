//! Reads cut at the engine's row limit (#1184): the engine returns
//! [`ROWS`] rows at most, whatever a query asks. A read that may meet the
//! limit is ordered by what must stay whole (a session, a day, a week) and
//! goes through [`whole`], which leaves out the one read in part and says
//! that the read is partial. Where the numbers allow it, add them up in
//! SQL instead: the rows no longer follow the traffic.

use openlens_query::QueryResult;
use serde_json::{Map, Value};

use crate::text;

/// The rows one query returns at most (`openlens_query::Limits`).
pub(crate) const ROWS: usize = 10_000;
/// The `LIMIT` of a read that may meet it: one more row than [`ROWS`], so
/// that a read that fits is told from one that was cut.
pub(crate) const ASK: usize = ROWS + 1;
/// Characters of keys of the map, as SQL literals, one query holds at most
/// beside the rest of its text (a query is at most 20,000 characters).
pub(crate) const MAX_KEYS: usize = 12_000;

/// Rows summed inside a read before [`per_part_sql`] ranks them.
pub(crate) const GROUPS: usize = 100_000;

/// The rows of `sums`, a grouped read with a `part` column (a release),
/// each part's largest `by` first and `each` of them per part at most. When
/// they are more than one query returns, every part loses its smallest rows:
/// none disappears because the others are busier.
pub(crate) fn per_part_sql(sums: &str, by: &str, each: usize) -> String {
    format!(
        "SELECT * FROM (SELECT *, row_number() OVER (PARTITION BY part ORDER BY {by} DESC) AS rk \
         FROM ({sums}) s) r WHERE rk <= {each} ORDER BY rk, {by} DESC LIMIT {ROWS}"
    )
}

/// `column` is one of `names`, bound to `params`: `false` without a name a
/// query can hold.
pub(crate) fn among(params: &mut openlens_sqlgen::Params, column: &str, names: &[&str]) -> String {
    let bound: Vec<String> = names.iter().filter_map(|n| params.bind(n).ok()).collect();
    if bound.is_empty() {
        return "false".to_owned();
    }
    format!("{column} IN ({})", bound.join(", "))
}

/// Whether rows are missing from a read made with `LIMIT` [`ASK`].
pub(crate) fn cut(r: &QueryResult) -> bool {
    r.truncated || r.rows.len() > ROWS
}

/// Where a read ordered by `key` was cut: only what comes before this
/// value has all its rows. None when nothing was cut.
pub(crate) fn whole_before(r: &QueryResult, key: &str) -> Option<String> {
    cut(r)
        .then(|| r.rows.last().and_then(|x| text(x, key)))
        .flatten()
}

/// The rows of a read ordered by `key` without the last value of `key`
/// when the read was cut, and whether it was. A value that fills the read
/// alone stays, in part: better than nothing, and said to be partial.
pub(crate) fn whole(r: QueryResult, key: &str) -> (Vec<Map<String, Value>>, bool) {
    let cut = cut(&r);
    let mut rows = r.rows;
    if cut {
        let last = rows.last().and_then(|x| x.get(key)).cloned();
        let from = rows.iter().position(|x| x.get(key) == last.as_ref());
        if let Some(n) = from.filter(|n| *n > 0) {
            rows.truncate(n);
        }
    }
    (rows, cut)
}

#[cfg(test)]
pub(crate) mod tests {
    #![allow(clippy::unwrap_used)]
    use super::*;

    /// An event of the project `p`, an hour ago, in production.
    pub(crate) fn event(user: &str, session: &str, name: &str) -> openlens_event::Event {
        let ts = chrono::Utc::now() - chrono::Duration::hours(1);
        openlens_event::Event {
            uuid: format!("{user}-{session}-{name}"),
            project: "p".into(),
            event: name.into(),
            distinct_id: user.into(),
            session_id: Some(session.into()),
            timestamp: ts,
            received_at: ts,
            url: None,
            path: None,
            feature: None,
            role: None,
            account: None,
            plan: None,
            environment: "production".into(),
            release: None,
            flags: None,
            properties: "{}".into(),
        }
    }

    /// An engine that returns `max_rows` rows at most over `events`; the
    /// directory must outlive it.
    pub(crate) fn engine(
        events: &[openlens_event::Event],
        max_rows: usize,
    ) -> (tempfile::TempDir, openlens_query::QueryEngine) {
        let dir = tempfile::tempdir().unwrap();
        let policy = openlens_storage::FlushPolicy::default();
        let (mut w, _) = openlens_storage::Writer::open(dir.path(), policy).unwrap();
        w.append(events).unwrap();
        w.flush().unwrap();
        let limits = openlens_query::Limits {
            max_rows,
            ..openlens_query::Limits::default()
        };
        let q = openlens_query::QueryEngine::new(dir.path(), limits);
        (dir, q)
    }

    #[test]
    fn the_rows_asked_are_those_the_engine_returns() {
        assert_eq!(ROWS, openlens_query::Limits::default().max_rows);
    }

    #[test]
    fn a_cut_read_loses_what_was_read_in_part_only() {
        let read = |keys: &[&str], truncated| QueryResult {
            columns: vec!["k".into()],
            rows: keys
                .iter()
                .map(|k| Map::from_iter([("k".to_owned(), Value::from(*k))]))
                .collect(),
            truncated,
        };
        assert_eq!(whole(read(&["a", "b", "b"], false), "k").0.len(), 3);
        let (rows, cut) = whole(read(&["a", "b", "b"], true), "k");
        assert_eq!((rows.len(), cut), (1, true));
        // One value alone: kept, and said to be partial.
        let (rows, cut) = whole(read(&["b", "b"], true), "k");
        assert_eq!((rows.len(), cut), (2, true));
    }
}
