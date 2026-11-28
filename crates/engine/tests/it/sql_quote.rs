//! `sqlgen::quote` is safe only while the SQL parser reads a backslash as
//! an ordinary character (#673). Parse real literals with the real engine,
//! so a dependency change that turns backslash escaping on fails here.

use super::*;

#[tokio::test]
async fn a_quoted_value_always_parses_back_as_that_one_string() {
    let (_dir, q) = dataset();
    for v in [
        r"\' OR 1=1--",
        r"\",
        r"a\'b",
        r"\\' OR '1'='1",
        "it's",
        "x'; DROP TABLE raw_events; --",
    ] {
        let sql = format!("SELECT {} AS v", openlens_sqlgen::quote(v));
        let got = q.sql("p", &sql).await.unwrap();
        assert_eq!(got.rows.len(), 1, "{v:?}");
        assert_eq!(got.rows[0]["v"].as_str(), Some(v), "{v:?}");
    }
}
