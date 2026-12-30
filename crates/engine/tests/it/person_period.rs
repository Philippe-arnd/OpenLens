//! What one person did over a period (#1404): the same from the daily
//! tables as from the events, in every zone.

use super::*;
use openlens_engine::person_period::{self, PersonPeriod};
use openlens_engine::rollups::day_features;
use openlens_featuremap::FeatureMap;
use openlens_storage::rollup;

const VERSION: i64 = 3;

fn map() -> (FeatureMap, i64) {
    let yaml = "features:\n  - key: search\n    name: Search\n    entry: { routes: ['/search'] }\n\
                \x20 - key: billing\n    name: Billing\n    entry: { routes: ['/billing'] }\n";
    (parse(yaml).map.unwrap(), VERSION)
}

/// One event of `who`, `days` ago, in the session of that day.
fn on(who: &str, days: i64, name: &str, path: &str) -> Event {
    let at = Utc::now() - Duration::days(days) - Duration::minutes(30);
    Event {
        uuid: format!("{who}-{days}-{name}-{path}"),
        project: "p".into(),
        event: name.into(),
        distinct_id: who.into(),
        session_id: Some(format!("{who}-{days}")),
        timestamp: at,
        received_at: at,
        url: None,
        path: Some(path.into()),
        feature: None,
        role: None,
        account: None,
        plan: None,
        environment: "production".into(),
        release: Some(if days > 9 { "v1" } else { "v2" }.into()),
        flags: None,
        properties: "{}".into(),
    }
}

/// Ana searched until yesterday, and opened billing before v2 came.
fn seed(more: &[Event]) -> tempfile::TempDir {
    let dir = tempfile::tempdir().unwrap();
    let (mut w, _) = Writer::open(dir.path(), FlushPolicy::default()).unwrap();
    let mut all = more.to_vec();
    for days in [1, 3, 5, 12] {
        all.push(on("ana", days, "$pageview", "/search"));
    }
    all.push(on("ana", 3, "$error", "/search"));
    for days in [20, 40] {
        all.push(on("ana", days, "$pageview", "/billing"));
    }
    // v2 came with somebody else.
    all.push(on("ben", 9, "$pageview", "/"));
    w.append(&all).unwrap();
    w.flush().unwrap();
    dir
}

async fn read(root: &std::path::Path, tz: &str, who: &str) -> PersonPeriod {
    let q = QueryEngine::new(root, Limits::default());
    let f = Filters {
        tz: tz.into(),
        ..Filters::default()
    };
    let f = person_period::filters(f, who);
    let period = f.period(&q, "p", 30).await.unwrap();
    person_period::read(&q, "p", Some(&map()), &f, period, who)
        .await
        .unwrap()
}

/// All of it but the period, which moves with the clock.
fn said(p: &PersonPeriod) -> serde_json::Value {
    let mut v = serde_json::to_value(p).unwrap();
    v.as_object_mut().unwrap().remove("period");
    v
}

#[tokio::test]
async fn the_days_the_sessions_and_the_features_of_one_person() {
    let dir = seed(&[]);
    let p = read(dir.path(), "UTC", "ana").await;
    assert_eq!(p.days.len(), 31, "30 days of 24 hours touch 31 days");
    let came = p.days.iter().filter(|d| d.active == Some(true)).count();
    assert_eq!((came, p.sessions, p.sessions_with_errors), (5, 5, 1));
    assert_eq!(p.errors.len(), 1);
    assert_eq!(p.errors[0].key.as_deref(), Some("search"));
    let features: Vec<_> = p
        .features
        .iter()
        .map(|f| {
            let since = f.not_since.as_deref();
            (f.name.as_str(), f.uses, f.before, since)
        })
        .collect();
    assert_eq!(
        features,
        [
            ("Search", 4, Some(0), None),
            ("Billing", 1, Some(1), Some("v2")),
        ]
    );
    assert_eq!(p.one_day, None);
}

#[tokio::test]
async fn the_daily_tables_say_the_same_as_the_events() {
    let dir = seed(&[]);
    let zones = ["UTC", "Europe/Paris", "America/Los_Angeles", "Asia/Kolkata"];
    let mut before = Vec::new();
    for tz in zones {
        before.push(said(&read(dir.path(), tz, "ana").await));
    }
    let q = QueryEngine::new(dir.path(), Limits::default());
    let (m, v) = map();
    let features = day_features(Some((&m, v)));
    let days = rollup::missing(dir.path(), "p", Utc::now()).unwrap();
    assert!(days.len() >= 5);
    for d in &days {
        let batches = q
            .rollup_day("p", &d.to_string(), None, &features)
            .await
            .unwrap();
        let erased = rollup::erasures(dir.path(), "p");
        assert!(rollup::write(dir.path(), "p", *d, erased, &batches).unwrap());
        // The closed days are read from their tables: no event is left.
        let events = openlens_storage::project_dir(dir.path(), "p").unwrap();
        std::fs::remove_dir_all(events.join(format!("date={d}"))).unwrap();
    }
    for (tz, before) in zones.iter().zip(before) {
        assert_eq!(said(&read(dir.path(), tz, "ana").await), before, "{tz}");
    }
}

/// An id made for one day has that day alone, and the answer says why.
#[tokio::test]
async fn somebody_measured_anonymously_has_one_day() {
    let who = "cku_0123456789abcdef0123";
    let dir = seed(&[on(who, 2, "$pageview", "/search")]);
    let p = read(dir.path(), "Europe/Paris", who).await;
    assert_eq!((p.days.len(), p.sessions), (1, 1));
    assert_eq!(p.one_day, Some(person_period::ONE_DAY));
    let f = &p.features[0];
    assert_eq!((f.uses, f.before, &f.not_since), (1, None, &None));
}

/// Over a period of the past, a feature they came back to after it was not
/// left at the next release. One they never opened again was.
#[tokio::test]
async fn a_past_period_knows_what_they_used_again_since() {
    let dir = seed(&[
        on("ana", 2, "$pageview", "/billing"),
        on("cy", 20, "$pageview", "/billing"),
    ]);
    let q = QueryEngine::new(dir.path(), Limits::default());
    let today = Utc::now().date_naive();
    // v2 came 9 days ago, after the last day read.
    let f = Filters {
        window: openlens_engine::Window::Range {
            from: today - Duration::days(30),
            to: today - Duration::days(11),
        },
        ..Filters::default()
    };
    let mut left = Vec::new();
    for who in ["ana", "cy"] {
        let f = person_period::filters(f.clone(), who);
        let period = f.period(&q, "p", 30).await.unwrap();
        let p = person_period::read(&q, "p", Some(&map()), &f, period, who)
            .await
            .unwrap();
        let billing = p.features.iter().find(|x| x.key == "billing").unwrap();
        assert_eq!(billing.uses, 1, "{who}: what came after is not in it");
        left.push(billing.not_since.clone());
    }
    assert_eq!(left, [None, Some("v2".to_owned())]);
}
