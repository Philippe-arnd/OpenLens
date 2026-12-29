//! An SQL result as the model reads it.

use openlens_query::QueryResult;
use serde_json::Value;

use super::MAX_ROWS;

/// Rows as TSV: header once, rounded numbers, at most 20 rows and a total.
pub(super) fn tsv(result: &QueryResult) -> String {
    let rows = &result.rows;
    if rows.is_empty() {
        return "(no rows)".into();
    }
    // Not the first row's keys: a row leaves out what it has no value for.
    let cols = &result.columns;
    let cell = |v: &Value| match v {
        Value::Null => String::new(),
        Value::Number(n) => match n.as_f64() {
            Some(f) if f.fract() != 0.0 => {
                if f.abs() >= 100.0 {
                    format!("{f:.0}")
                } else {
                    let r = format!("{f:.3}");
                    r.trim_end_matches('0').trim_end_matches('.').to_owned()
                }
            }
            _ => n.to_string(),
        },
        Value::String(s) => s
            .replace(['\t', '\n', '\r'], " ")
            .chars()
            .take(80)
            .collect(),
        other => other.to_string(),
    };
    let mut out = cols.join("\t");
    for r in rows.iter().take(MAX_ROWS) {
        out.push('\n');
        out.push_str(
            &cols
                .iter()
                .map(|c| r.get(c).map(cell).unwrap_or_default())
                .collect::<Vec<_>>()
                .join("\t"),
        );
    }
    if rows.len() > MAX_ROWS {
        out.push_str(&format!("\n({} rows in all, {MAX_ROWS} shown)", rows.len()));
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn result(columns: &[&str], rows: Vec<Value>) -> QueryResult {
        QueryResult {
            columns: columns.iter().map(|c| (*c).to_owned()).collect(),
            rows: rows
                .into_iter()
                .filter_map(|r| r.as_object().cloned())
                .collect(),
            truncated: false,
        }
    }

    #[test]
    fn tool_results_are_compact_tsv() {
        let rows = (0..25)
            .map(|i| json!({ "feature": format!("f\t{i}"), "rate": 0.123_456 }))
            .collect();
        let t = tsv(&result(&["feature", "rate"], rows));
        assert!(t.starts_with("feature\trate\nf 0\t0.123"));
        assert!(t.ends_with("(25 rows in all, 20 shown)"));
        assert_eq!(tsv(&result(&["feature"], Vec::new())), "(no rows)");
    }

    #[test]
    fn a_large_number_keeps_its_zeros() {
        for (value, read) in [
            (1200.4, "1200"),
            (1499.6, "1500"),
            (-300.2, "-300"),
            (2.5, "2.5"),
            (10.0001, "10"),
        ] {
            let t = tsv(&result(&["avg"], vec![json!({ "avg": value })]));
            assert_eq!(t, format!("avg\n{read}"));
        }
    }

    #[test]
    fn a_column_empty_in_the_first_row_is_there() {
        let rows = vec![json!({ "n": 90 }), json!({ "feature": "export", "n": 7 })];
        assert_eq!(
            tsv(&result(&["feature", "n"], rows)),
            "feature\tn\n\t90\nexport\t7"
        );
    }
}
