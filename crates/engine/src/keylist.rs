//! The feature map's keys and events in SQL: a map holds up to 500
//! features, and its lists written out go over the characters one query
//! holds (20,000), so every read that named them failed on a large map.
//!
//! A short list is written in the query. A long one is a function of the
//! query layer that holds it ([`openlens_query::functions`]), as the map's
//! rules are: the query keeps its shape, so what it reads and what it
//! filters first do not change, and its text no longer follows the map.

use std::collections::BTreeSet;
use std::hash::{DefaultHasher, Hash, Hasher};

use openlens_query::functions;

use crate::{Result, lit};

/// Characters of a list written in a query. Past it, the list is a
/// function: a query may hold the same list several times.
const WRITTEN: usize = 3_000;

/// Whether `column` is one of `values`, as `column IN (…)`; `FALSE` when
/// there is none.
pub(crate) fn among<'a>(column: &str, values: impl IntoIterator<Item = &'a str>) -> Result<String> {
    let values: BTreeSet<&str> = values.into_iter().collect();
    if values.is_empty() {
        return Ok("FALSE".to_owned());
    }
    let list = values
        .iter()
        .map(|v| lit(v))
        .collect::<Result<Vec<_>>>()?
        .join(", ");
    if list.len() <= WRITTEN {
        return Ok(format!("{column} IN ({list})"));
    }
    Ok(held(column, &values))
}

/// [`among`] with a function whatever the length of the list, as the ids of
/// people need: they stay out of the text of the query, so out of the logs.
pub(crate) fn held(column: &str, values: &BTreeSet<&str>) -> String {
    let name = format!("one_of_{:016x}", hash(values));
    functions::define_set(&name, values.iter().copied());
    format!("{name}({column})")
}

/// What `column` becomes by `pairs` (a value, and what it becomes), in SQL;
/// NULL for any other value. Of two pairs for one value, the first counts.
pub(crate) fn recoded(column: &str, pairs: &[(&str, &str)]) -> Result<String> {
    if pairs.is_empty() {
        return Ok("CAST(NULL AS VARCHAR)".to_owned());
    }
    let mut arms = String::new();
    for (from, to) in pairs {
        arms.push_str(&format!(" WHEN {} THEN {}", lit(from)?, lit(to)?));
    }
    if arms.len() <= WRITTEN {
        return Ok(format!("CASE {column}{arms} END"));
    }
    let name = format!("recoded_{:016x}", hash(&pairs));
    if !functions::is_defined(&name) {
        let mut to = std::collections::HashMap::new();
        for (k, v) in pairs {
            to.entry((*k).to_owned()).or_insert_with(|| (*v).to_owned());
        }
        functions::define(
            &name,
            1,
            std::sync::Arc::new(move |a: &[Option<&str>], out: &mut String| {
                match a.first().copied().flatten().and_then(|v| to.get(v)) {
                    Some(v) => {
                        out.push_str(v);
                        true
                    }
                    None => false,
                }
            }),
        );
    }
    Ok(format!("{name}({column})"))
}

/// The same list, the same function.
fn hash(values: &impl Hash) -> u64 {
    let mut h = DefaultHasher::new();
    values.hash(&mut h);
    h.finish()
}

#[cfg(test)]
mod large_map;

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used)]
    use super::*;
    use crate::whole::tests::{engine, event};

    /// Written out or held by a function, a list answers the same, for a
    /// value in it, one that is not and none at all.
    #[tokio::test]
    async fn a_long_list_answers_as_a_short_one() {
        let mut quoted = event("u3", "s3", "it's");
        quoted.path = Some("/x".into());
        let all = [event("u1", "s1", "k0"), event("u2", "s2", "other"), quoted];
        let (_dir, q) = engine(&all, 100);
        let many: Vec<String> = (0..WRITTEN / 5).map(|i| format!("k{i}")).collect();
        let short = ["k0", "it's"];
        let long: Vec<&str> = many.iter().map(String::as_str).chain(short).collect();
        let read = async |list: &[&str]| {
            let pairs: Vec<(&str, &str)> = list.iter().map(|k| (*k, "in")).collect();
            let sql = format!(
                "SELECT event, {} AS one, {} AS of_null, {} AS became FROM events ORDER BY event",
                among("event", list.iter().copied()).unwrap(),
                among("path", list.iter().copied()).unwrap(),
                recoded("event", &pairs).unwrap(),
            );
            (sql.len(), q.sql("p", &sql).await.unwrap().rows)
        };
        let ((short_len, a), (long_len, b)) = (read(&short).await, read(&long).await);
        assert_eq!(a.len(), all.len());
        assert_eq!(a, b);
        // The text does not follow the list.
        assert!(long_len < short_len + WRITTEN, "{long_len}");
        assert_eq!(among("event", []).unwrap(), "FALSE");
    }
}
