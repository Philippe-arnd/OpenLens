//! Form analytics (#232): which field makes people give up. From `$field`
//! (a field left, with time spent and whether it changed) and `$submit`
//! events, per form: starts, submits, abandonment, time to fill, the last
//! field before giving up, and fields people come back to.
//!
//! Everything is counted per fill (D-279): sending the form ends one, and
//! the next field entered starts another, in the same session or not. A
//! field left after the form was sent, but entered before (sent with the
//! Enter key), belongs to the fill that was sent. A form refused by the
//! server and sent again is two fills: `$submit` does not say which of
//! them was accepted.
//!
//! Above the daily budget the SDK sends `$field` from a sample of sessions
//! only (#702, D-107), each with the rate as `$sample`: a session counts
//! for `1 / $sample` sessions, so starts, submits and the per-field counts
//! stay absolute numbers. A session without `$field` (not drawn) is not a
//! start, so its `$submit` is not counted either and shares stay unbiased.

use std::collections::{BTreeMap, HashMap};

use openlens_featuremap::FeatureMap;
use openlens_query::QueryEngine;
use serde::Serialize;

use crate::whole::{ASK, whole};
use crate::{Filters, Result, SAMPLE_WEIGHT, float, int, source, text};

/// One field of a form.
#[derive(Debug, Clone, Default, Serialize)]
pub struct FieldStats {
    /// Name (or label).
    pub name: String,
    /// Fills that touched it. The name is from when a session counted
    /// once, whatever it filled.
    pub sessions: i64,
    /// Abandoned fills where it was the last field touched.
    pub last_before_leaving: i64,
    /// Fills that came back to it after another field (a correction), each
    /// counted once.
    pub revisited: i64,
    /// Median time spent in it (ms).
    pub median_ms: i64,
    /// Its place in the form, from 1: the fields by the median rank at which
    /// the fills first reach them, then by name (#1393). The list itself is
    /// in another order.
    pub position: usize,
}

/// One form.
#[derive(Debug, Clone, Default, Serialize)]
pub struct FormStats {
    /// `name` or `id` of the form, else the page path.
    pub form: String,
    /// Page it was seen on most.
    pub path: String,
    /// Fills started.
    pub starts: i64,
    /// Of them, submitted.
    pub submits: i64,
    /// Median time to fill, for submitted fills (seconds).
    pub median_secs: f64,
    /// Fields, the most abandoned first.
    pub fields: Vec<FieldStats>,
    /// A session that abandoned it (for a replay link).
    pub abandoned_session: Option<String>,
    /// Counted on part of the period's sessions, each of them whole: one
    /// read does not return more (#1184).
    pub partial: bool,
}

impl FormStats {
    /// Share of starts that did not submit.
    #[must_use]
    pub fn abandonment(&self) -> f64 {
        1.0 - self.submits as f64 / self.starts.max(1) as f64
    }
}

/// Twice the median of `v`: a whole number, the two values in the middle
/// counting the same when there is an even number of them.
fn twice_median(v: &mut [usize]) -> usize {
    v.sort_unstable();
    let at = |i: usize| v.get(i).copied().unwrap_or_default();
    at(v.len().saturating_sub(1) / 2) + at(v.len() / 2)
}

fn median(v: &mut [i64]) -> i64 {
    if v.is_empty() {
        return 0;
    }
    v.sort_unstable();
    v[v.len() / 2]
}

/// One field visit or submit, in time order within a session.
#[derive(Debug, Clone)]
pub struct Step {
    /// Session.
    pub session: String,
    /// Form key.
    pub form: String,
    /// Field name, None for a submit.
    pub field: Option<String>,
    /// Time in the field (ms).
    pub ms: i64,
    /// When it was left, or the form submitted (ms since the epoch).
    pub at: i64,
    /// Page.
    pub path: String,
    /// Sessions this step stands for: `1 / $sample` of a sampled `$field`,
    /// else 1 (#702).
    pub weight: f64,
}

/// Per form while folding: the stats, each field with its times, the
/// fill times of sent forms, and the pages it was seen on.
type Acc = (
    FormStats,
    HashMap<String, (FieldStats, Vec<i64>)>,
    Vec<i64>,
    HashMap<String, i64>,
);

/// Fold ordered steps into per-form stats. Pure (unit-tested).
#[must_use]
pub fn fold(steps: &[Step]) -> Vec<FormStats> {
    #[derive(Default)]
    struct Fill {
        fields: Vec<(String, i64)>,
        submitted: Option<i64>,
        path: String,
        weight: f64,
    }
    // Weighted counts while folding, rounded at the end.
    #[derive(Default)]
    struct Counts {
        starts: f64,
        submits: f64,
        fields: HashMap<String, [f64; 3]>,
        // The rank at which each fill first reached each field.
        ranks: HashMap<String, Vec<usize>>,
    }
    let mut fills: BTreeMap<(String, String), Vec<Fill>> = BTreeMap::new();
    for s in steps {
        let list = fills
            .entry((s.form.clone(), s.session.clone()))
            .or_default();
        // The first fill not submitted yet or, for a field, submitted since
        // the field was entered; none: another one starts.
        let entered = s.at - s.ms;
        let i = list.partition_point(|x| {
            x.submitted
                .is_some_and(|at| s.field.is_none() || at < entered)
        });
        if i == list.len() {
            list.push(Fill::default());
        }
        let x = &mut list[i];
        if x.path.is_empty() {
            x.path.clone_from(&s.path);
        }
        match &s.field {
            Some(f) => {
                x.fields.push((f.clone(), s.ms));
                x.weight = x.weight.max(s.weight.max(1.0));
            }
            None => x.submitted = Some(s.at),
        }
    }
    let mut counts: HashMap<String, Counts> = HashMap::new();
    let mut forms: BTreeMap<String, Acc> = BTreeMap::new();
    let each = fills
        .iter()
        .flat_map(|(key, list)| list.iter().map(move |v| (key, v)))
        .filter(|(_, v)| !v.fields.is_empty());
    for ((form, session), v) in each {
        let e = forms.entry(form.clone()).or_insert_with(|| {
            (
                FormStats {
                    form: form.clone(),
                    ..FormStats::default()
                },
                HashMap::new(),
                Vec::new(),
                HashMap::new(),
            )
        });
        let w = v.weight;
        let c = counts.entry(form.clone()).or_default();
        c.starts += w;
        *e.3.entry(v.path.clone()).or_default() += 1;
        if v.submitted.is_some() {
            c.submits += w;
            e.2.push(v.fields.iter().map(|f| f.1).sum());
        } else if e.0.abandoned_session.is_none() {
            e.0.abandoned_session = Some(session.clone());
        }
        // Where each field was last touched, and whether this fill already
        // came back to it.
        let mut seen: HashMap<&str, (usize, bool)> = HashMap::new();
        for (i, (f, ms)) in v.fields.iter().enumerate() {
            let fs = e.1.entry(f.clone()).or_insert_with(|| {
                (
                    FieldStats {
                        name: f.clone(),
                        ..FieldStats::default()
                    },
                    Vec::new(),
                )
            });
            fs.1.push(*ms);
            let fc = c.fields.entry(f.clone()).or_default();
            let back = match seen.get(f.as_str()) {
                // Back to a field after another one: a correction.
                Some((prev, false)) if *prev + 1 < i => {
                    fc[2] += w;
                    true
                }
                Some((_, back)) => *back,
                None => {
                    fc[0] += w;
                    let ranks = c.ranks.entry(f.clone()).or_default();
                    ranks.push(seen.len() + 1);
                    false
                }
            };
            seen.insert(f.as_str(), (i, back));
        }
        if v.submitted.is_none()
            && let Some((last, _)) = v.fields.last()
        {
            c.fields.entry(last.clone()).or_default()[1] += w;
        }
    }
    let n = |x: f64| x.round() as i64;
    let mut out: Vec<FormStats> = forms
        .into_values()
        .map(|(mut f, fields, mut times, paths)| {
            let mut c = counts.remove(&f.form).unwrap_or_default();
            (f.starts, f.submits) = (n(c.starts), n(c.submits));
            f.median_secs = median(&mut times) as f64 / 1000.0;
            f.path = paths
                .into_iter()
                .max_by(|a, b| a.1.cmp(&b.1).then(b.0.cmp(&a.0)))
                .map(|p| p.0)
                .unwrap_or_default();
            let mut fl: Vec<FieldStats> = fields
                .into_values()
                .map(|(mut s, mut ms)| {
                    s.median_ms = median(&mut ms);
                    if let Some(fc) = c.fields.get(&s.name) {
                        (s.sessions, s.last_before_leaving, s.revisited) =
                            (n(fc[0]), n(fc[1]), n(fc[2]));
                    }
                    s
                })
                .collect();
            let mut order: Vec<(usize, String)> = c
                .ranks
                .iter_mut()
                .map(|(name, ranks)| (twice_median(ranks), name.clone()))
                .collect();
            order.sort_unstable();
            for x in &mut fl {
                let at = order.iter().position(|(_, name)| *name == x.name);
                x.position = at.map_or(0, |i| i + 1);
            }
            fl.sort_by(|a, b| {
                b.last_before_leaving
                    .cmp(&a.last_before_leaving)
                    .then(b.sessions.cmp(&a.sessions))
                    .then(a.name.cmp(&b.name))
            });
            f.fields = fl;
            f
        })
        .collect();
    out.sort_by(|a, b| b.starts.cmp(&a.starts).then(a.form.cmp(&b.form)));
    out
}

/// The longest time in a field the SDK sends (ms).
const MAX_MS: i64 = 3_600_000;

/// Forms of the last 30 days, or of the period of `f`; past what one read returns, on part of the
/// sessions, whole ([`FormStats::partial`]).
pub async fn forms(
    q: &QueryEngine,
    project: &str,
    map: Option<&FeatureMap>,
    f: &Filters,
) -> Result<Vec<FormStats>> {
    let period = f.period(q, project, 30).await?;
    forms_over(q, project, map, f, &period).await
}

/// [`forms`] of `period`.
pub(crate) async fn forms_over(
    q: &QueryEngine,
    project: &str,
    map: Option<&FeatureMap>,
    f: &Filters,
    period: &crate::PagePeriod,
) -> Result<Vec<FormStats>> {
    let q = &q.with_params(&f.params()?);
    let src = source(map);
    let w = period.clause(f)?;
    let form =
        "coalesce(regexp_match(properties, '\"\\$form\":\"([^\"]{1,100})\"')[1], path, '(page)')";
    let sql = format!(
        "SELECT session_id, {form} AS form, regexp_match(properties, '\"\\$field\":\"([^\"]{{1,60}})\"')[1] AS field, \
         TRY_CAST(regexp_match(properties, '\"\\$ms\":([0-9]+)')[1] AS BIGINT) AS ms, event, coalesce(path, '') AS path, \
         date_part('epoch', timestamp) AS left_at, {SAMPLE_WEIGHT} AS w \
         FROM {src} WHERE {w} AND event IN ('$field', '$submit') AND session_id IS NOT NULL \
         ORDER BY session_id, timestamp LIMIT {ASK}"
    );
    let (rows, partial) = whole(q.sql(project, &sql).await?, "session_id");
    let steps: Vec<Step> = rows
        .iter()
        .filter_map(|r| {
            let event = text(r, "event")?;
            let field = if event == "$field" {
                Some(text(r, "field")?)
            } else {
                None
            };
            Some(Step {
                session: text(r, "session_id")?,
                form: text(r, "form")?,
                field,
                ms: int(r, "ms").min(MAX_MS),
                at: (float(r, "left_at") * 1000.0).round() as i64,
                path: text(r, "path").unwrap_or_default(),
                weight: r
                    .get("w")
                    .and_then(serde_json::Value::as_f64)
                    .unwrap_or(1.0),
            })
        })
        .collect();
    let mut out = fold(&steps);
    for x in &mut out {
        x.partial = partial;
    }
    Ok(out)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn st(session: &str, field: Option<&str>, ms: i64) -> Step {
        Step {
            session: session.into(),
            form: "signup".into(),
            field: field.map(Into::into),
            ms,
            at: 0,
            path: "/signup".into(),
            weight: 1.0,
        }
    }

    #[test]
    fn finds_the_field_where_people_give_up() {
        let steps = vec![
            st("a", Some("email"), 2000),
            st("a", Some("password2"), 1000),
            st("a", None, 0),
            st("b", Some("email"), 3000),
            st("b", Some("phone"), 9000),
            st("c", Some("email"), 1000),
            st("c", Some("phone"), 4000),
            st("c", Some("email"), 500),
            st("d", Some("email"), 1000),
            st("d", Some("phone"), 2000),
        ];
        let f = &fold(&steps)[0];
        assert_eq!((f.starts, f.submits), (4, 1));
        assert!((f.abandonment() - 0.75).abs() < 1e-9);
        assert_eq!(f.fields[0].name, "phone", "the top drop-off");
        assert_eq!(f.fields[0].last_before_leaving, 2);
        let email = f
            .fields
            .iter()
            .find(|x| x.name == "email")
            .unwrap_or(&f.fields[0]);
        assert_eq!(
            (email.sessions, email.revisited),
            (4, 1),
            "c came back to email"
        );
        assert!((f.median_secs - 3.0).abs() < 1e-9);
        assert_eq!(f.path, "/signup");
        assert!(f.abandoned_session.is_some());
    }

    /// Steps of one session, each `(field, ms in it, second it ended)`.
    fn day(steps: &[(Option<&str>, i64, i64)]) -> FormStats {
        let steps: Vec<Step> = steps
            .iter()
            .map(|(field, ms, at)| Step {
                at: at * 1000,
                ..st("clerk", *field, *ms)
            })
            .collect();
        fold(&steps).remove(0)
    }

    /// A form filled again and again in one session: each fill has its own
    /// time and its own end, and filling it again is no correction.
    #[test]
    fn a_form_filled_twice_in_a_session_is_two_fills() {
        let f = day(&[
            (Some("label"), 10_000, 10),
            (Some("amount"), 30_000, 40),
            (None, 0, 41),
            (Some("label"), 10_000, 60),
            (Some("amount"), 30_000, 90),
            (None, 0, 91),
            (Some("label"), 5_000, 100),
        ]);
        assert_eq!((f.starts, f.submits), (3, 2));
        assert!((f.median_secs - 40.0).abs() < 1e-9, "{f:?}");
        let label = f.fields.iter().find(|x| x.name == "label").unwrap();
        assert_eq!((label.sessions, label.last_before_leaving), (3, 1));
        assert!(f.fields.iter().all(|x| x.revisited == 0), "{f:?}");
    }

    /// Sent with the Enter key, the field is left after the form is sent:
    /// it ends that fill and starts none.
    #[test]
    fn a_field_left_after_the_form_was_sent_starts_no_fill() {
        let one = day(&[(None, 0, 5), (Some("email"), 9_000, 9)]);
        assert_eq!((one.starts, one.submits), (1, 1), "{one:?}");
        // Sent twice in a row, then the field is left.
        let twice = day(&[
            (Some("email"), 2_000, 3),
            (None, 0, 8),
            (None, 0, 9),
            (Some("password"), 7_000, 11),
        ]);
        assert_eq!((twice.starts, twice.submits), (1, 1), "{twice:?}");
        assert!((twice.median_secs - 9.0).abs() < 1e-9);
    }

    /// Someone who goes back and forth between two fields hesitates once.
    #[test]
    fn a_fill_counts_once_among_those_that_came_back() {
        let back_and_forth = ["email", "phone", "email", "phone", "email"];
        let steps: Vec<_> = (1..)
            .zip(back_and_forth)
            .map(|(at, f)| (Some(f), 500, at))
            .collect();
        for x in day(&steps).fields {
            assert_eq!((x.sessions, x.revisited), (1, 1), "{x:?}");
        }
    }

    /// Filled in order twice, then once backwards: the majority says. Equal
    /// ranks go by name, and the list keeps its own order.
    #[test]
    fn the_fields_have_the_place_where_most_fills_reach_them() {
        let fill = |session: &str, fields: [&str; 3]| fields.map(|f| st(session, Some(f), 100));
        let mut steps = Vec::new();
        for (session, fields) in [
            ("a", ["name", "email", "code"]),
            ("b", ["name", "email", "code"]),
            ("c", ["code", "email", "name"]),
        ] {
            steps.extend(fill(session, fields));
        }
        let place = |steps: &[Step]| {
            let mut all: Vec<(usize, String)> = fold(steps)
                .remove(0)
                .fields
                .into_iter()
                .map(|x| (x.position, x.name))
                .collect();
            all.sort();
            all.into_iter().map(|x| x.1).collect::<Vec<_>>()
        };
        assert_eq!(place(&steps), ["name", "email", "code"]);
        assert_eq!(fold(&steps)[0].fields[0].name, "code", "the most left at");
        // Once each way: every median rank is the same.
        assert_eq!(place(&steps[3..]), ["code", "email", "name"]);
        // Coming back to a field does not move it.
        steps.push(st("b", Some("name"), 100));
        assert_eq!(place(&steps), ["name", "email", "code"]);
    }

    /// `$field` sent from a sample of sessions (#702): counts are scaled
    /// back up, shares are unchanged.
    #[test]
    fn sampled_fields_count_for_the_sessions_they_stand_for() {
        let all = vec![
            st("a", Some("email"), 1000),
            st("a", None, 0),
            st("b", Some("email"), 1000),
        ];
        let sampled: Vec<Step> = all
            .iter()
            .map(|s| Step {
                weight: 4.0,
                ..s.clone()
            })
            .collect();
        let (f, g) = (&fold(&all)[0], &fold(&sampled)[0]);
        assert!(g.starts > f.starts && g.submits > f.submits, "{g:?}");
        assert!((g.abandonment() - f.abandonment()).abs() < 1e-9);
        assert!(g.fields[0].sessions > f.fields[0].sessions);
    }

    /// Past the engine's rows, the last session read is not shown as one
    /// that gave up (#1184).
    #[tokio::test]
    async fn a_cut_read_leaves_out_the_session_read_in_part_and_says_so() {
        use crate::whole::tests::{engine, event};
        let all: Vec<_> = (0..4)
            .flat_map(|i| {
                [("$field", 0), ("$submit", 1)].map(|(name, after)| {
                    let mut e = event(&format!("u{i}"), &format!("s{i}"), name);
                    e.path = Some("/join".into());
                    e.properties = r#"{"$form":"signup","$field":"email","$ms":900}"#.into();
                    e.timestamp += chrono::Duration::seconds(after);
                    e
                })
            })
            .collect();
        for (max_rows, starts, partial) in [(100, 4, false), (5, 2, true)] {
            let (_dir, q) = engine(&all, max_rows);
            let list = forms(&q, "p", None, &Filters::default()).await.unwrap();
            assert_eq!((list[0].starts, list[0].partial), (starts, partial));
            assert_eq!(list[0].submits, starts, "everyone sent it: {list:?}");
        }
    }
}
