//! How each page did (#1391): the visits where it was fast, and the recorded
//! sessions with a click without effect on it.
//!
//! - A visit is fast on a page by the rule of Performance
//!   ([`crate::performance`]): none of the measures it sent there is over the
//!   good limit of its vital. A browser does not send every measure, so one
//!   good measure alone makes a fast visit, and a visit that sent none is not
//!   counted. A page without a measure has no share, never 0%.
//! - The recorded sessions are read from the small file kept beside each
//!   recording ([`crate::frictions::derive`]), never from the recording. One
//!   without that file is in no count, and said ([`Recordings::unread`]).

use std::collections::{BTreeSet, HashMap};
use std::path::Path;

use openlens_query::{QueryEngine, visit_vitals_sql};
use openlens_replay::Summary;
use serde::Serialize;

use crate::frictions::{clip, derive};
use crate::performance::{MEASURED, Visits, good_sql, visits_of};
use crate::session_digest::Kind;
use crate::{Filters, PagePeriod, Result, text};

/// Session ids of one query: they are at most 64 characters each, and a query
/// 20,000.
const ID_BATCH: usize = 200;

/// The recorded sessions that saw a page.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize)]
pub struct RecordedPage {
    /// Recorded sessions that saw it.
    pub sessions: usize,
    /// Of them, those with a click without effect on it.
    pub without_effect: usize,
}

/// The visits of each page, from the measures its events hold; `w` is the
/// `WHERE` clause of the period and of the pages.
pub(crate) async fn fast(
    q: &QueryEngine,
    project: &str,
    src: &str,
    w: &str,
) -> Result<HashMap<String, Visits>> {
    let sql = format!(
        "SELECT path, count(*) AS visits, sum(CASE WHEN {good} THEN 1 ELSE 0 END) AS good FROM \
           (SELECT path, session_id, {worst} FROM {src} WHERE {w} AND event = '$vital' \
            AND path IS NOT NULL AND session_id IS NOT NULL GROUP BY path, session_id) v \
         WHERE {MEASURED} GROUP BY path",
        good = good_sql(),
        worst = visit_vitals_sql(),
    );
    let rows = q.sql(project, &sql).await?.rows;
    Ok(rows
        .iter()
        .filter_map(|r| Some((text(r, "path")?, visits_of(r))))
        .collect())
}

/// What the recordings say of the pages.
#[derive(Debug, Default)]
pub(crate) struct Recordings {
    /// By page, as cut in the file beside a recording.
    pages: HashMap<String, RecordedPage>,
    /// Recordings whose moments are not read yet.
    pub unread: usize,
}

impl Recordings {
    /// Those of the page `path`; none when no recorded session saw it.
    pub(crate) fn of(&self, path: &str) -> Option<RecordedPage> {
        self.pages.get(&clip(path)).copied()
    }
}

/// Look at the files beside the recordings of `list`, one at a time. Blocking
/// file work.
pub(crate) fn scan(root: &Path, project: &str, list: &[Summary]) -> Recordings {
    let mut out = Recordings::default();
    for s in list {
        let Some(kept) = derive::kept(root, project, s) else {
            out.unread += 1;
            continue;
        };
        let dead: BTreeSet<&str> = kept
            .spots
            .iter()
            .filter(|x| x.kind == Kind::DeadClick)
            .filter_map(|x| x.page.as_deref())
            .collect();
        let seen: BTreeSet<&str> = kept.pages.iter().map(String::as_str).collect();
        for page in seen {
            let p = out.pages.entry(page.to_owned()).or_default();
            p.sessions += 1;
            p.without_effect += usize::from(dead.contains(page));
        }
    }
    out
}

/// Those of `list` that `f` keeps: a recording holds neither its environment
/// nor the role or the release, its events do.
pub(crate) async fn kept_by(
    q: &QueryEngine,
    project: &str,
    src: &str,
    f: &Filters,
    period: &PagePeriod,
    mut list: Vec<Summary>,
) -> Result<Vec<Summary>> {
    list.retain(|s| openlens_replay::valid_id(&s.session_id));
    list.sort_by_key(|s| s.started);
    let q = &q.with_params(&f.params()?);
    let w = period.clause(f)?;
    let mut kept: BTreeSet<String> = BTreeSet::new();
    // Each batch is of neighbours in time: it reads their few days only.
    for batch in list.chunks(ID_BATCH) {
        let first = batch.iter().map(|s| s.started.date_naive()).min();
        let last = batch.iter().map(|s| s.updated.date_naive()).max();
        let (Some(first), Some(last)) = (first, last) else {
            continue;
        };
        // A recording id is `[A-Za-z0-9_-]{1,64}` (checked): safe as a literal.
        let ids: Vec<String> = batch
            .iter()
            .map(|s| format!("'{}'", s.session_id))
            .collect();
        let sql = format!(
            "SELECT DISTINCT session_id FROM {src} WHERE {w} AND date >= '{first}' \
             AND date <= '{last}' AND event = '$pageview' AND session_id IN ({})",
            ids.join(", ")
        );
        let rows = q.sql(project, &sql).await?.rows;
        kept.extend(rows.iter().filter_map(|r| text(r, "session_id")));
    }
    list.retain(|s| kept.contains(&s.session_id));
    Ok(list)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::frictions::{Derived, RULES, Spot};
    use crate::whole::tests::{engine, event};

    fn vital(session: &str, path: &str, name: &str, value: f64) -> openlens_event::Event {
        let mut e = event(session, session, "$vital");
        e.uuid = format!("{session}{path}{name}{value}");
        e.path = Some(path.into());
        e.properties = format!(r#"{{"$name":"{name}","$value":{value}}}"#);
        e
    }

    /// The written rule: what a visit sent decides, and a page is judged on
    /// its own measures.
    #[tokio::test]
    async fn a_visit_is_fast_when_nothing_it_sent_is_over_its_limit() {
        let all = [
            // One slow load is enough, whatever the others.
            vital("a", "/home", "LCP", 900.0),
            vital("a", "/home", "LCP", 9000.0),
            // The two measures it lacks count for nothing.
            vital("b", "/home", "CLS", 0.01),
            // Slow on another page.
            vital("b", "/pay", "INP", 2000.0),
            // Not one of the three.
            vital("c", "/slow-server", "TTFB", 9000.0),
        ];
        let (_dir, q) = engine(&all, 100);
        let f = Filters::default();
        let q = q.with_params(&f.params().unwrap());
        let w = f.clause(30).unwrap();
        let got = fast(&q, "p", &crate::source(None), &w).await.unwrap();
        assert_eq!((got["/home"].good, got["/home"].visits), (1, 2));
        assert_eq!((got["/pay"].good, got["/pay"].visits), (0, 1));
        assert!(!got.contains_key("/slow-server"), "no share, not 0%");
    }

    /// Record `session` with what is kept beside it: the pages it saw, and
    /// those with a click without effect. None: not read yet.
    fn record(root: &Path, session: &str, kept: Option<(&[&str], &[&str])>) -> Summary {
        let at = chrono::Utc::now() - chrono::Duration::hours(1);
        let events = serde_json::value::RawValue::from_string("[]".into()).unwrap();
        openlens_replay::append(root, "p", session, "ann", 0, &events, at).unwrap();
        let s = openlens_replay::one(root, "p", session).unwrap().unwrap();
        if let Some((pages, dead)) = kept {
            let spot = |page: &&str| Spot {
                kind: Kind::DeadClick,
                ms: 9,
                page: Some((*page).to_owned()),
                element: None,
                feature: None,
                page_feature: false,
            };
            let d = Derived {
                rules: RULES,
                chunks: s.chunks,
                bytes: s.bytes,
                pages: pages.iter().map(|p| (*p).to_owned()).collect(),
                spots: dead.iter().map(spot).collect(),
                ..Derived::default()
            };
            let d = serde_json::to_vec(&d).unwrap();
            openlens_replay::write_derived(root, "p", session, derive::NAME, &d).unwrap();
        }
        s
    }

    #[test]
    fn clicks_without_effect_come_with_the_recorded_sessions_of_the_page() {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path();
        let list = [
            // Twice on one page: one session.
            record(root, "a", Some((&["/home", "/pay"], &["/pay", "/pay"]))),
            record(root, "b", Some((&["/pay"], &[]))),
            record(root, "c", None),
        ];
        let got = scan(root, "p", &list);
        let of = |p: &str| got.of(p).map(|x| (x.without_effect, x.sessions));
        assert_eq!(of("/pay"), Some((1, 2)));
        assert_eq!(of("/home"), Some((0, 1)));
        assert_eq!(of("/other"), None, "none recorded: absent, not 0");
        assert_eq!(got.unread, 1);
    }

    /// A recording counts for the environment its events name.
    #[tokio::test]
    async fn only_the_recordings_the_filters_keep_count() {
        let dir = tempfile::tempdir().unwrap();
        let list = ["a", "b", "c"]
            .map(|s| record(dir.path(), s, None))
            .to_vec();
        let mut all = ["a", "b", "c"].map(|s| event(s, s, "$pageview"));
        all[1].environment = "staging".into();
        all[2].role = Some("admin".into());
        let (_dir, q) = engine(&all, 100);
        for (f, want) in [
            (Filters::default(), vec!["a", "c"]),
            (
                Filters {
                    role: Some("admin".into()),
                    ..Filters::default()
                },
                vec!["c"],
            ),
        ] {
            let period = f.period(&q, "p", 30).await.unwrap();
            let src = crate::source(None);
            let kept = kept_by(&q, "p", &src, &f, &period, list.clone())
                .await
                .unwrap();
            let mut ids: Vec<&str> = kept.iter().map(|s| s.session_id.as_str()).collect();
            ids.sort_unstable();
            assert_eq!(ids, want);
        }
    }
}
