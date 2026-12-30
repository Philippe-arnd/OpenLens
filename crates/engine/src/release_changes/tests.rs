use super::*;
use crate::verdict_read::{Against, compare_release};
use openlens_event::Event;
use openlens_query::Limits;
use openlens_storage::{FlushPolicy, Writer};

const HOUR: i64 = 3_600;

/// `people` people on `release`, `hours` ago, the first `failing` of them
/// with an error.
fn events(release: &str, hours: i64, people: usize, failing: usize) -> Vec<Event> {
    let ts = Utc::now() - chrono::Duration::hours(hours);
    let mut out = Vec::new();
    for u in 0..people {
        let ev = |event: &str, properties: &str| Event {
            uuid: format!("{release}-{u}-{event}"),
            project: "p".into(),
            event: event.into(),
            distinct_id: format!("u{u}"),
            session_id: Some(format!("{release}-s{u}")),
            timestamp: ts,
            received_at: ts,
            url: None,
            path: Some("/".into()),
            feature: None,
            role: None,
            account: None,
            plan: None,
            environment: "production".into(),
            release: Some(release.into()),
            flags: None,
            properties: properties.into(),
        };
        out.push(ev("$pageview", "{}"));
        if u < failing {
            out.push(ev("$error", r#"{"$message":"boom"}"#));
        }
    }
    out
}

/// A store with `events`, whose engine keeps long numbers as the server's
/// does.
fn stored(dir: &std::path::Path, events: &[Event]) -> QueryEngine {
    let (mut w, _) = Writer::open(dir, FlushPolicy::default()).unwrap();
    w.append(events).unwrap();
    w.flush().unwrap();
    QueryEngine::new(dir, Limits::default()).keeping_long()
}

async fn list(q: &QueryEngine) -> Releases {
    crate::releases::releases(q, "p", "UTC", Some("production"), &[], &[])
        .await
        .unwrap()
}

fn scope(touched: &HashMap<String, Vec<String>>) -> Scope<'_> {
    Scope {
        environment: "production",
        tz: "UTC",
        map: None,
        goals: &[],
        touched,
    }
}

/// The list at `now`, and whether some releases are to be compared.
async fn shown(q: &QueryEngine, now: DateTime<Utc>) -> (Releases, bool) {
    let mut r = list(q).await;
    let touched = HashMap::new();
    let more = put(q, "p", &scope(&touched), &mut r, now).await.unwrap();
    (r, more)
}

async fn compare_all(q: &QueryEngine, now: DateTime<Utc>) -> usize {
    let r = list(q).await;
    let touched = HashMap::new();
    compare(q, "p", scope(&touched), &r, now).await.unwrap()
}

fn of<'a>(r: &'a Releases, release: &str) -> &'a ReleaseChanges {
    let x = r.releases.iter().find(|x| x.release == release).unwrap();
    x.changes.as_ref().unwrap()
}

/// Three releases: the second one fails more, and is over; the third one
/// does not, and is in use.
fn three() -> Vec<Event> {
    let mut all = events("v1", 10 * 24, 60, 3);
    all.extend(events("v2", 8 * 24, 60, 50));
    all.extend(events("v3", 1, 60, 3));
    all
}

#[tokio::test]
async fn the_counts_of_the_list_are_those_of_the_full_report() {
    let dir = tempfile::tempdir().unwrap();
    let q = stored(dir.path(), &three());
    let now = Utc::now();

    // Nothing is compared for a page: it says so.
    let (r, more) = shown(&q, now).await;
    assert!(more, "the server has releases to compare");
    assert_eq!(of(&r, "v3").state, State::NotComparedYet);
    assert_eq!(of(&r, "v3").better, None);
    assert_eq!(of(&r, "v1").state, State::NoReleaseBefore);
    assert_eq!(of(&r, "v1").with, None);

    assert_eq!(compare_all(&q, now).await, 2);
    let (r, more) = shown(&q, now).await;
    assert!(!more, "nothing left to compare");
    assert_eq!(r.changes_left_out, 0);
    let touched = HashMap::new();
    for (release, before) in [("v2", "v1"), ("v3", "v2")] {
        let against = Against::Release(before.to_owned());
        let s = scope(&touched);
        let full = compare_release(&q, "p", s, &r.releases, release, &against, now);
        let full = full.await.unwrap().unwrap();
        let counted = of(&r, release);
        assert_eq!(counted.state, State::Compared);
        assert_eq!(counted.with.as_deref(), Some(before));
        assert_eq!(counted.better, Some(full.better), "{release}");
        assert_eq!(counted.worse, Some(full.worse), "{release}");
    }
    assert!(of(&r, "v2").worse > Some(0), "more sessions with errors");
    assert!(of(&r, "v3").better > Some(0), "fewer");
}

#[tokio::test]
async fn a_release_that_is_over_is_compared_once_until_an_erasure() {
    let dir = tempfile::tempdir().unwrap();
    let q = stored(dir.path(), &three());
    let now = Utc::now();
    assert_eq!(compare_all(&q, now).await, 2);
    assert_eq!(compare_all(&q, now).await, 0, "both are kept");

    // The next hour: the last one is shown, and compared again.
    let next = now + chrono::Duration::seconds(HOUR);
    let (r, more) = shown(&q, next).await;
    assert_eq!(of(&r, "v3").state, State::Compared);
    assert!(more);
    assert_eq!(compare_all(&q, next).await, 1, "v2 is over");

    // Much later, the release in use only is to compare.
    let later = now + chrono::Duration::seconds(5 * HOUR);
    let (r, more) = shown(&q, later).await;
    assert_eq!(of(&r, "v2").state, State::Compared);
    assert_eq!(of(&r, "v3").state, State::NotComparedYet);
    assert!(more);

    q.kept().forget("p");
    let (r, _) = shown(&q, now).await;
    assert_eq!(of(&r, "v2").state, State::NotComparedYet);
    assert_eq!(compare_all(&q, Utc::now()).await, 2);
}

#[tokio::test]
async fn the_newest_ten_are_compared_and_the_answer_counts_the_others() {
    let dir = tempfile::tempdir().unwrap();
    let all: Vec<Event> = (0..12)
        .flat_map(|i| events(&format!("v{i:02}"), (13 - i) * 24, 2, 0))
        .collect();
    let q = stored(dir.path(), &all);
    let now = Utc::now();
    assert_eq!(compare_all(&q, now).await, MOST);
    let (r, more) = shown(&q, now).await;
    assert!(!more);
    assert_eq!(r.changes_left_out, 2);
    let with: Vec<&str> = r
        .releases
        .iter()
        .filter(|x| x.changes.is_some())
        .map(|x| x.release.as_str())
        .collect();
    assert_eq!(with.len(), MOST);
    // The oldest of the ten has one before it, that has no counts.
    assert_eq!(of(&r, "v02").with.as_deref(), Some("v01"));
    assert!(!with.contains(&"v01"));
}

/// An engine that keeps nothing never asks for a comparison: each reader
/// would pay for one that nobody sees.
#[tokio::test]
async fn an_engine_that_keeps_nothing_compares_nothing() {
    let dir = tempfile::tempdir().unwrap();
    drop(stored(dir.path(), &three()));
    let q = QueryEngine::new(dir.path(), Limits::default());
    let (r, more) = shown(&q, Utc::now()).await;
    assert!(!more);
    assert_eq!(of(&r, "v3").state, State::NotComparedYet);
}
