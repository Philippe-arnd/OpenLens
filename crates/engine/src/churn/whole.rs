//! The churn report put together (D-390): what is about now, the rate of
//! each day, and what people did before they left. The last one reads the
//! events of 90 days several times, so it covers the days that are over and
//! is kept until the next one ends. The server counts it behind the pages.

use std::sync::Arc;

use chrono::{DateTime, Utc};
use openlens_featuremap::FeatureMap;
use openlens_query::QueryEngine;

use super::daily::{Ask, KEPT, days};
use super::*;
use crate::{EngineError, Filters, Result, source};

/// The name the part about what people did is kept under.
const REASONS: &str = "churn reasons";

/// The part about what people did before they left, for one reader.
struct Reasons<'a> {
    q: &'a QueryEngine,
    project: &'a str,
    map: Option<&'a FeatureMap>,
    f: &'a Filters,
    ask: Ask,
}

impl Reasons<'_> {
    /// The key on the UTC day of `now`. The features of an event come from
    /// the map in force, so it holds how they are read.
    fn key(&self, now: DateTime<Utc>) -> String {
        format!("{} {}", self.ask.key(now.date_naive()), source(self.map))
    }

    /// It, counted for the days over at `now` unless it is kept already. A
    /// failure is not kept: the next one who asks counts it again.
    async fn count(&self, now: DateTime<Utc>) -> Result<Arc<ChurnReport>> {
        let scan = Box::pin(async {
            let made = people::reasons(self.q, self.project, self.map, self.f, now).await?;
            Ok::<_, EngineError>(Arc::new(made))
        });
        if !self.q.keeps_long() {
            return scan.await;
        }
        let kept = self.q.kept();
        let kept = kept.get(self.project, REASONS, self.key(now), |_| KEPT, scan);
        Ok(kept.await?.value)
    }

    /// The kept one, of the days over at `now`.
    fn kept(&self, now: DateTime<Utc>) -> Option<Arc<ChurnReport>> {
        let kept = self.q.kept();
        let kept = kept.peek::<Arc<ChurnReport>>(self.project, REASONS, self.key(now));
        kept.map(|kept| kept.value)
    }

    /// Since when it is being counted.
    fn since(&self, now: DateTime<Utc>) -> Option<DateTime<Utc>> {
        let kept = self.q.kept();
        kept.under_way(self.project, REASONS, self.key(now))
    }
}

/// The churn report of a project. It waits for every part of it.
///
/// # Errors
/// A failed query, or a filter that is not acceptable.
pub async fn churn(
    q: &QueryEngine,
    project: &str,
    map: Option<&FeatureMap>,
    f: &Filters,
    quiet: Quiet,
) -> Result<ChurnReport> {
    let now = Utc::now();
    // One after the other: each may hold a row per person.
    let light = light::report(q, project, map, f, quiet).await?;
    let anyone = crate::any_person(q, project).await?;
    let daily = days(q, project, map, f, (anyone, true)).await?;
    let ask = Ask::of(map, f, anyone);
    let reasons = Reasons {
        q,
        project,
        map,
        f,
        ask,
    };
    let reasons = reasons.count(now).await?;
    Ok(ChurnReport {
        daily: Some(daily),
        ..people::with(light, &reasons)
    })
}

/// [`churn`] for a page, which does not wait for what people did before they
/// left: the one of the day before is given until the new one is there, or
/// else `counting` says that it is on its way. Also whether the caller has to
/// start [`count_reasons`]: the server counts the default filters by itself.
///
/// An engine that keeps nothing has nothing to give later: it counts it now.
///
/// # Errors
/// As [`churn`], for the other parts.
pub async fn churn_at_once(
    q: &QueryEngine,
    project: &str,
    map: Option<&FeatureMap>,
    f: &Filters,
    quiet: Quiet,
) -> Result<(ChurnReport, bool)> {
    if !q.keeps_long() {
        return Ok((churn(q, project, map, f, quiet).await?, false));
    }
    let now = Utc::now();
    let light = light::report(q, project, map, f, quiet).await?;
    let anyone = crate::any_person(q, project).await?;
    let daily = days(q, project, map, f, (anyone, false)).await?;
    let ask = Ask::of(map, f, anyone);
    let ahead = ask.ahead();
    let reasons = Reasons {
        q,
        project,
        map,
        f,
        ask,
    };
    let today = reasons.kept(now);
    let start = today.is_none() && !ahead && reasons.since(now).is_none();
    let kept = today.or_else(|| reasons.kept(now - Duration::days(1)));
    let whole = match kept {
        Some(kept) => people::with(light, &kept),
        None => ChurnReport {
            counting: Some(Counting {
                since: reasons.since(now),
            }),
            ..light
        },
    };
    let whole = ChurnReport {
        daily: Some(daily),
        ..whole
    };
    Ok((whole, start))
}

/// Count what people did before they left, for `f`, unless it is kept:
/// whether it did.
///
/// # Errors
/// A failed query, or a filter that is not acceptable.
pub async fn count_reasons(
    q: &QueryEngine,
    project: &str,
    map: Option<&FeatureMap>,
    f: &Filters,
) -> Result<bool> {
    let now = Utc::now();
    let anyone = crate::any_person(q, project).await?;
    let ask = Ask::of(map, f, anyone);
    let reasons = Reasons {
        q,
        project,
        map,
        f,
        ask,
    };
    if reasons.kept(now).is_some() {
        return Ok(false);
    }
    reasons.count(now).await?;
    Ok(true)
}

/// The people who have not churned and pass the limits `quiet`, without the
/// parts of the report that nobody asked for.
///
/// # Errors
/// As [`churn`].
pub async fn quiet_people(
    q: &QueryEngine,
    project: &str,
    map: Option<&FeatureMap>,
    f: &Filters,
    quiet: Quiet,
) -> Result<Vec<QuietUser>> {
    let report = light::report(q, project, map, f, quiet).await?;
    Ok(report.quiet)
}

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used)]
    use openlens_query::Limits;
    use openlens_storage::{FlushPolicy, Writer};

    use super::*;
    use crate::whole::tests::event;

    /// The events of the last visits, `days` ago.
    fn visits(of: &[(&str, &[i64])]) -> Vec<openlens_event::Event> {
        let mut all = Vec::new();
        for (who, days) in of {
            for ago in *days {
                let mut e = event(who, &format!("{who}-{ago}"), "$pageview");
                e.timestamp = Utc::now() - Duration::days(*ago);
                e.path = Some("/page".into());
                all.push(e);
            }
        }
        all
    }

    fn write(dir: &std::path::Path, events: &[openlens_event::Event]) {
        let (mut w, _) = Writer::open(dir, FlushPolicy::default()).unwrap();
        w.append(events).unwrap();
        w.flush().unwrap();
    }

    fn server(dir: &std::path::Path) -> QueryEngine {
        QueryEngine::new(dir, Limits::default()).keeping_long()
    }

    /// An event of today changes the numbers of now and runs no query of the
    /// kept part. The end of a day runs them again.
    #[tokio::test]
    async fn an_event_of_today_does_not_count_the_kept_part_again_and_a_new_day_does() {
        let dir = tempfile::tempdir().unwrap();
        write(
            dir.path(),
            &visits(&[("ann", &[60, 40]), ("bob", &[50, 3])]),
        );
        let q = server(dir.path());
        let f = Filters::default();
        let of = async |q: &QueryEngine| {
            let r = churn(q, "p", None, &f, Quiet::default());
            r.await.unwrap()
        };
        let first = of(&q).await;
        let yesterday = Utc::now().date_naive() - Duration::days(1);
        assert_eq!(first.counted_to, Some(yesterday.to_string()));
        assert_eq!((first.users, first.last_place[0].1), (2, 1));

        write(dir.path(), &visits(&[("ann", &[0]), ("eve", &[0])]));
        // The queries of the kept part cannot run any more.
        let broken = q.failing_for_tests(&["AS all_c", "AS adopters"]);
        let again = of(&broken).await;
        assert_eq!((again.users, again.last_place[0].1), (3, 1));

        let anyone = crate::any_person(&broken, "p").await.unwrap();
        let reasons = Reasons {
            q: &broken,
            project: "p",
            map: None,
            f: &f,
            ask: Ask::of(None, &f, anyone),
        };
        let tomorrow = Utc::now() + Duration::days(1);
        assert!(reasons.count(tomorrow).await.is_err(), "counted again");
        let reasons = Reasons { q: &q, ..reasons };
        let next = reasons.count(tomorrow).await.unwrap();
        let today = Utc::now().date_naive().to_string();
        assert_eq!(next.counted_to, Some(today));
        // Ann is back: nobody has left.
        assert!(next.last_place.is_empty(), "{next:?}");
    }

    /// A page is given what is ready. The rest is on its way, or failed and
    /// is tried again.
    #[tokio::test]
    async fn a_page_has_the_numbers_of_now_when_the_kept_part_is_not_there() {
        let dir = tempfile::tempdir().unwrap();
        write(
            dir.path(),
            &visits(&[("ann", &[60, 40]), ("bob", &[50, 3])]),
        );
        let q = server(dir.path());
        let team = Filters {
            internal: true,
            ..Filters::default()
        };
        let page = |f: Filters| {
            let q = q.clone();
            async move {
                let page = churn_at_once(&q, "p", None, &f, Quiet::default());
                let (r, start) = page.await.unwrap();
                (r.users, r.counting.is_some(), start)
            }
        };
        let all = Filters::default();
        assert_eq!(page(all.clone()).await, (2, true, false), "the server does");
        assert_eq!(page(team).await, (2, true, true));

        let broken = q.failing_for_tests(&["AS all_c"]);
        assert!(count_reasons(&broken, "p", None, &all).await.is_err());
        assert_eq!(page(all.clone()).await, (2, true, false));
        assert!(count_reasons(&q, "p", None, &all).await.unwrap());
        assert!(!count_reasons(&q, "p", None, &all).await.unwrap(), "kept");
        assert_eq!(page(all.clone()).await, (2, false, false));

        // An erasure empties it, also while it is being counted.
        q.kept().forget("p");
        assert_eq!(page(all.clone()).await, (2, true, false));
        let counted = async {
            let of = Reasons {
                q: &q,
                project: "p",
                map: None,
                f: &all,
                ask: Ask::of(None, &all, crate::any_person(&q, "p").await.unwrap()),
            };
            let (now, kept) = (Utc::now(), q.kept());
            let scan = async {
                kept.forget("p");
                people::reasons(&q, "p", None, &all, now)
                    .await
                    .map(Arc::new)
            };
            let made = kept.get("p", REASONS, of.key(now), |_| KEPT, scan);
            made.await.map(|made| made.value.counted_to.is_some())
        };
        assert!(counted.await.unwrap());
        assert_eq!(page(all).await, (2, true, false), "not kept");
    }
}
