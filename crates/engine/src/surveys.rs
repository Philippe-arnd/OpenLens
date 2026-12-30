//! The answers of the micro-surveys (D-016): the count of each mark or
//! choice, and the free answers.
//!
//! An answer is a **mark** when it is one that its question offers: 1 to 5,
//! yes or no, or one of the choices. Anything else is a **free answer**: what
//! a person wrote. A question that is gone, or whose kind changed, keeps its
//! marks by the same rule, so nothing written is taken for a mark. The free
//! answers are read only for a caller who may read personal text (D-116); the
//! others get their number.

use std::collections::BTreeMap;

use openlens_featuremap::FeatureMap;
use openlens_flags::survey::Survey;
use openlens_query::QueryEngine;
use openlens_sqlgen::Params;
use serde::Serialize;

use crate::{Filters, PagePeriod, Result, float, int, lit, text, unescaped};

/// Free answers listed of each survey, newest first.
const LATEST: usize = 10;
/// Different free answers counted one by one, over every survey.
const MAX_TEXTS: usize = 2_000;
/// Marks a question may offer when nothing says its kind.
const MARKS: [&str; 7] = ["1", "2", "3", "4", "5", "yes", "no"];

/// The survey an answer is of, as SQL.
pub(crate) const KEY: &str = r#"regexp_match(properties, '"\$survey":"([a-z0-9_-]+)"')[1]"#;
/// What was answered, as SQL: escaped, as it is stored.
pub(crate) const ANSWER: &str = r#"coalesce(regexp_match(properties, '"\$answer":"((?:[^"\\]|\\.){0,500})"')[1], regexp_match(properties, '"\$answer":([0-9]+)')[1])"#;
/// 1 when it was closed without an answer, as SQL.
const DISMISSED: &str = r#"CASE WHEN properties LIKE '%"$dismissed":true%' THEN 1 ELSE 0 END"#;

/// The answers to one survey over a period.
#[derive(Debug, Clone, Default, Serialize)]
pub struct SurveyResults {
    /// Survey key.
    pub key: String,
    /// `(answer, count)`, most frequent first. The free answers are in it only
    /// for a caller who may read them.
    pub answers: Vec<(String, i64)>,
    /// `(mark, count)` for each mark or choice that the question offers, in
    /// its order, those nobody gave included (#1398).
    pub marks: Vec<(String, i64)>,
    /// Everyone who answered.
    pub answered: i64,
    /// Of them, those who wrote a free answer.
    pub texts: i64,
    /// People who closed it without answering.
    pub dismissed: i64,
    /// Mean answer, for ratings (1–5).
    pub mean: Option<f64>,
    /// Mean rating per canonical role, for ratings.
    pub by_role: Vec<(String, f64, i64)>,
    /// Latest free-text answers (at most 10), newest first; empty for a
    /// caller who may not read them.
    pub latest_text: Vec<String>,
}

/// What a question offers; none: a text.
fn offered(s: &Survey) -> Option<Vec<String>> {
    let of = |all: &[&str]| all.iter().map(|x| (*x).to_owned()).collect();
    match s.kind.as_str() {
        "rating" => Some(of(&MARKS[..5])),
        "yes_no" => Some(of(&MARKS[5..])),
        "choice" => Some(s.choices.clone()),
        _ => None,
    }
}

/// `v` as it stands inside the stored properties.
fn stored(v: &str) -> String {
    let json = serde_json::Value::from(v).to_string();
    json.get(1..json.len() - 1).unwrap_or_default().to_owned()
}

/// Whether the answer `answer` to the survey `key` (two SQL expressions) is a
/// mark of its question, as SQL.
fn mark_sql(key: &str, answer: &str, surveys: &[Survey], params: &mut Params) -> Result<String> {
    let mut texts = Vec::new();
    let mut whens = String::new();
    for s in surveys {
        let k = lit(&s.key)?;
        let Some(marks) = offered(s) else {
            texts.push(k);
            continue;
        };
        // A choice that no query value can hold is counted as a text.
        let marks: Vec<String> = marks
            .iter()
            .filter_map(|m| params.bind(&stored(m)).ok())
            .collect();
        if marks.is_empty() {
            texts.push(k);
        } else if whens.len() < crate::whole::MAX_KEYS {
            whens.push_str(&format!(
                " WHEN {key} = {k} THEN {answer} IN ({})",
                marks.join(", ")
            ));
        }
    }
    if !texts.is_empty() {
        whens.push_str(&format!(" WHEN {key} IN ({}) THEN false", texts.join(", ")));
    }
    let any = MARKS.map(|m| format!("'{m}'")).join(", ");
    let is_mark = format!("{answer} IN ({any})");
    if whens.is_empty() {
        // No survey in the project: a CASE without a WHEN is no SQL.
        return Ok(is_mark);
    }
    Ok(format!("CASE{whens} ELSE {is_mark} END"))
}

/// Whether an event of `$survey` holds a free answer, as SQL over its
/// `properties`.
pub(crate) fn free_sql(surveys: &[Survey], params: &mut Params) -> Result<String> {
    Ok(format!(
        "{KEY} IS NOT NULL AND {ANSWER} IS NOT NULL AND {DISMISSED} = 0 AND NOT ({})",
        mark_sql(KEY, ANSWER, surveys, params)?
    ))
}

/// The feature whose event `event` is: its success event, else one of its
/// steps, else one it declares.
#[must_use]
pub fn feature_of(map: Option<&FeatureMap>, event: &str) -> Option<String> {
    let all = &map?.features;
    all.iter()
        .find(|f| f.success.as_deref() == Some(event))
        .or_else(|| all.iter().find(|f| f.steps.iter().any(|s| s == event)))
        .or_else(|| {
            all.iter()
                .find(|f| f.events.iter().any(|e| e.name == event))
        })
        .map(|f| f.key.clone())
}

/// The answers of every survey seen in `period`, each read by its question in
/// `surveys`; the free answers themselves only when `texts`.
pub async fn survey_results(
    q: &QueryEngine,
    project: &str,
    src: &str,
    f: &Filters,
    period: &PagePeriod,
    surveys: &[Survey],
    texts: bool,
) -> Result<Vec<SurveyResults>> {
    let mut params = f.params()?;
    let mark = mark_sql("k", "a", surveys, &mut params)?;
    let q = &q.with_params(&params);
    let w = period.clause(f)?;
    let base = format!(
        "SELECT k, a, d, role, timestamp, {mark} AS mark FROM \
           (SELECT {KEY} AS k, {ANSWER} AS a, {DISMISSED} AS d, role, timestamp \
            FROM {src} WHERE {w} AND event = '$survey') e \
         WHERE k IS NOT NULL AND (d = 1 OR a IS NOT NULL)"
    );
    // What was written leaves the engine for nobody who may not read it.
    let counts_sql = format!(
        "SELECT k, a, d, count(*) AS n FROM \
           (SELECT k, CASE WHEN d = 0 AND mark THEN a END AS a, d FROM ({base}) s) g \
         GROUP BY k, a, d ORDER BY n DESC, k, a"
    );
    let roles_sql = format!(
        "SELECT k, coalesce(role, 'not identified') AS role, avg(TRY_CAST(a AS DOUBLE)) AS m, count(*) AS n \
         FROM ({base}) s WHERE d = 0 AND mark AND TRY_CAST(a AS DOUBLE) BETWEEN 1 AND 5 GROUP BY k, role \
         ORDER BY k, role"
    );
    let written_sql = format!(
        "SELECT k, a, count(*) AS n FROM ({base}) s WHERE d = 0 AND NOT mark \
         GROUP BY k, a ORDER BY n DESC, k, a LIMIT {MAX_TEXTS}"
    );
    let latest_sql = format!(
        "SELECT k, a FROM (SELECT k, a, timestamp, \
           row_number() OVER (PARTITION BY k ORDER BY timestamp DESC) AS rk \
         FROM ({base}) s WHERE d = 0 AND NOT mark) r WHERE rk <= {LATEST} ORDER BY k, rk"
    );
    let written = async |sql: &str| match texts {
        true => q.sql(project, sql).await.map(|r| r.rows),
        false => Ok(Vec::new()),
    };
    let (counts, roles, written, latest) = futures::try_join!(
        q.sql(project, &counts_sql),
        q.sql(project, &roles_sql),
        written(&written_sql),
        written(&latest_sql)
    )?;

    let mut out: BTreeMap<String, SurveyResults> = BTreeMap::new();
    for r in &counts.rows {
        let Some(k) = text(r, "k") else { continue };
        let s = out.entry(k.clone()).or_insert_with(|| SurveyResults {
            key: k,
            ..SurveyResults::default()
        });
        let n = int(r, "n");
        if int(r, "d") == 1 {
            s.dismissed += n;
            continue;
        }
        s.answered += n;
        match text(r, "a") {
            Some(a) => s.answers.push((unescaped(a), n)),
            None => s.texts += n,
        }
    }
    let of = |rows: &[serde_json::Map<String, serde_json::Value>], key: &str| {
        rows.iter()
            .filter(|r| text(r, "k").as_deref() == Some(key))
            .cloned()
            .collect::<Vec<_>>()
    };
    let mut out: Vec<SurveyResults> = out.into_values().collect();
    for s in &mut out {
        let offers = surveys.iter().find(|x| x.key == s.key).map(offered);
        s.marks = match offers {
            Some(marks) => marks
                .unwrap_or_default()
                .into_iter()
                .map(|m| {
                    let given = s.answers.iter().find(|(a, _)| *a == m);
                    let n = given.map_or(0, |x| x.1);
                    (m, n)
                })
                .collect(),
            // The question is gone: the marks it was given.
            None => {
                let mut seen = s.answers.clone();
                seen.sort();
                seen
            }
        };
        let rated: Vec<(f64, i64)> = s
            .answers
            .iter()
            .filter_map(|(a, n)| {
                a.parse::<f64>()
                    .ok()
                    .filter(|v| (1.0..=5.0).contains(v))
                    .map(|v| (v, *n))
            })
            .collect();
        let total: i64 = rated.iter().map(|x| x.1).sum();
        if total > 0 {
            s.mean = Some(rated.iter().map(|(v, n)| v * *n as f64).sum::<f64>() / total as f64);
        }
        s.by_role = of(&roles.rows, &s.key)
            .iter()
            .map(|r| {
                let role = text(r, "role").unwrap_or_default();
                (role, float(r, "m"), int(r, "n"))
            })
            .collect();
        for r in of(&written, &s.key) {
            s.answers
                .push((unescaped(text(&r, "a").unwrap_or_default()), int(&r, "n")));
        }
        s.answers.sort_by_key(|a| std::cmp::Reverse(a.1));
        s.latest_text = of(&latest, &s.key)
            .iter()
            .filter_map(|r| text(r, "a"))
            .map(unescaped)
            .collect();
    }
    out.sort_by(|a, b| {
        (b.answered + b.dismissed)
            .cmp(&(a.answered + a.dismissed))
            .then(a.key.cmp(&b.key))
    });
    Ok(out)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::whole::tests::{engine, event};

    pub(crate) fn survey(key: &str, kind: &str, choices: &[&str]) -> Survey {
        Survey {
            key: key.into(),
            question: "?".into(),
            kind: kind.into(),
            choices: choices.iter().map(|c| (*c).to_owned()).collect(),
            trigger: "saved".into(),
            enabled: true,
            sample: 100,
            roles: Vec::new(),
            target: None,
        }
    }

    /// One event per `(survey, answer)`; none: dismissed.
    fn answers(all: &[(&str, Option<serde_json::Value>)]) -> Vec<openlens_event::Event> {
        (0..)
            .zip(all)
            .map(|(i, (key, answer))| {
                let mut e = event(&format!("u{i}"), &format!("s{i}"), "$survey");
                e.uuid = format!("e{i}");
                e.timestamp += chrono::Duration::seconds(i);
                e.properties = match answer {
                    Some(a) => serde_json::json!({"$survey": key, "$answer": a}),
                    None => serde_json::json!({"$survey": key, "$dismissed": true}),
                }
                .to_string();
                e
            })
            .collect()
    }

    async fn read(
        all: &[(&str, Option<serde_json::Value>)],
        surveys: &[Survey],
        texts: bool,
    ) -> Vec<SurveyResults> {
        let (_dir, q) = engine(&answers(all), 1_000);
        let f = Filters::default();
        let period = f.period(&q, "p", 30).await.unwrap();
        let src = crate::source(None);
        survey_results(&q, "p", &src, &f, &period, surveys, texts)
            .await
            .unwrap()
    }

    fn marks(r: &SurveyResults) -> Vec<(&str, i64)> {
        r.marks.iter().map(|(m, n)| (m.as_str(), *n)).collect()
    }

    #[tokio::test]
    async fn a_rating_counts_each_mark_those_nobody_gave_included() {
        let all = [
            ("useful", Some(5.into())),
            ("useful", Some(5.into())),
            ("useful", Some(2.into())),
            ("useful", None),
        ];
        let r = &read(&all, &[survey("useful", "rating", &[])], false).await[0];
        assert_eq!(marks(r), [("1", 0), ("2", 1), ("3", 0), ("4", 0), ("5", 2)]);
        assert_eq!((r.answered, r.dismissed, r.texts), (3, 1, 0));
        assert_eq!(r.mean, Some(4.0));
    }

    #[tokio::test]
    async fn yes_or_no_and_choices_are_counted_in_their_order() {
        let surveys = [
            survey("again", "yes_no", &[]),
            survey("how", "choice", &["By \"mail\"", "Élan", "Other"]),
        ];
        let all = [
            ("again", Some("no".into())),
            ("how", Some("Élan".into())),
            ("how", Some("By \"mail\"".into())),
            ("how", Some("Élan".into())),
        ];
        let all = read(&all, &surveys, false).await;
        assert_eq!(
            marks(&all[0]),
            [("By \"mail\"", 1), ("Élan", 2), ("Other", 0)]
        );
        assert_eq!(marks(&all[1]), [("yes", 0), ("no", 1)]);
        assert!(all.iter().all(|r| r.texts == 0 && r.mean.is_none()));
    }

    /// Whatever the kind, what was written is given to nobody who may not
    /// read it: a number typed in a text, an answer that is no choice.
    #[tokio::test]
    async fn what_people_wrote_is_a_number_unless_it_may_be_read() {
        let surveys = [
            survey("why", "text", &[]),
            survey("how", "choice", &["Mail", "Phone"]),
        ];
        let all = [
            ("why", Some("too slow".into())),
            ("why", Some("0612345678".into())),
            ("why", Some("yes".into())),
            ("how", Some("Mail".into())),
            ("how", Some("a pigeon".into())),
            ("gone", Some("old words".into())),
            ("gone", Some(4.into())),
        ];
        let counted = read(&all, &surveys, false).await;
        let of = |all: &[SurveyResults], key: &str| -> SurveyResults {
            all.iter().find(|r| r.key == key).cloned().unwrap()
        };
        assert_eq!(
            (of(&counted, "why").texts, of(&counted, "why").answered),
            (3, 3)
        );
        assert_eq!(marks(&of(&counted, "how")), [("Mail", 1), ("Phone", 0)]);
        assert_eq!(of(&counted, "how").texts, 1);
        assert_eq!(marks(&of(&counted, "gone")), [("4", 1)]);
        let json = serde_json::to_string(&counted).unwrap();
        for written in ["slow", "0612345678", "pigeon", "old words"] {
            assert!(!json.contains(written), "{json}");
        }
        assert!(of(&counted, "why").answers.is_empty(), "{json}");

        let read = read(&all, &surveys, true).await;
        assert_eq!(
            of(&read, "why").latest_text,
            ["yes", "0612345678", "too slow"]
        );
        assert_eq!(of(&read, "how").latest_text, ["a pigeon"], "no choice here");
        assert_eq!(of(&read, "why").answers.len(), 3);
        for r in &read {
            let sum: i64 = r.answers.iter().map(|a| a.1).sum();
            assert_eq!(sum, r.answered, "{r:?}");
        }
    }

    #[test]
    fn an_event_is_of_the_feature_it_ends_first() {
        let map = openlens_featuremap::parse(
            "features:\n  - key: draft\n    name: Draft\n    steps: [saved, sent]\n  - key: mail\n    name: Mail\n    success: sent\n",
        )
        .map;
        let of = |event| feature_of(map.as_ref(), event);
        assert_eq!(of("sent").as_deref(), Some("mail"));
        assert_eq!(of("saved").as_deref(), Some("draft"));
        assert_eq!(of("other"), None);
        assert_eq!(feature_of(None, "sent"), None);
    }
}
