//! How fast an account became a team (#1103, D-250): when its first
//! member signed up, and when its `n`-th did.

use super::*;

impl Meta {
    /// Per account with at least `n` known members (the team's own left
    /// out), the seconds between the signup of its first member and of its
    /// `n`-th. A signup is the date the app gave, else the first
    /// `identify` (docs/kpis.md).
    pub fn account_growth(&self, project: &str, n: i64) -> Result<Vec<(String, i64)>> {
        self.read(|c| {
            let mut st = c.prepare(
                "SELECT account, max(at) - min(at) FROM (
                   SELECT m.account AS account, m.at AS at,
                          row_number() OVER (PARTITION BY m.account ORDER BY m.at) AS nth
                   FROM (SELECT p.account AS account,
                                coalesce(p.signed_up / 1000000,
                                         CAST(strftime('%s', p.first_seen) AS INTEGER)) AS at
                         FROM persons p
                         LEFT JOIN person_ids i ON i.project = p.project AND i.person = p.distinct_id
                         WHERE p.project = ?1 AND p.account IS NOT NULL AND p.account <> ''
                           AND coalesce(i.internal, 0) = 0) m
                   WHERE m.at IS NOT NULL) r
                 WHERE nth <= ?2 GROUP BY account HAVING count(*) = ?2",
            )?;
            let rows = st.query_map(params![project, n], |r| Ok((r.get(0)?, r.get(1)?)))?;
            Ok(rows.collect::<rusqlite::Result<_>>()?)
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn an_account_grew_from_its_first_signup_to_its_nth() {
        let m = Meta::in_memory().unwrap();
        let start = Utc::now() - chrono::Duration::days(40);
        for (who, account, day) in [
            ("a1", "acme", 0),
            ("a2", "acme", 2),
            ("a3", "acme", 9),
            ("a4", "acme", 30),
            ("d1", "duo", 0),
            ("d2", "duo", 1),
        ] {
            let at = start + chrono::Duration::days(day);
            m.identify("p", who, None, Some(account), None, at).unwrap();
        }
        // `duo` never reached three members; the fourth of `acme` is no
        // part of the time to three.
        assert_eq!(
            m.account_growth("p", 3).unwrap(),
            vec![("acme".to_owned(), 9 * 86_400)]
        );
        assert!(m.account_growth("other", 3).unwrap().is_empty());
    }
}
