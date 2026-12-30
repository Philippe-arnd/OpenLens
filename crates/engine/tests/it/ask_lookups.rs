//! The lookups of Ask that read a curve, a page and the feedback (#1435).

use openlens_engine::commands::ask::lookups::{
    FeedbackInput, GetFeedback, GetPage, GetTrend, PageInput, Themes, Trend, TrendInput,
};
use openlens_engine::commands::{Caller, Command, Error};
use openlens_engine::rollups::day_features;
use openlens_engine::{Window, feedback_themes};
use openlens_featuremap::FeatureMap;
use openlens_query::Reads;
use openlens_storage::rollup;

use super::maintenance::TestHost;
use super::*;

fn map() -> FeatureMap {
    parse(
        "features:\n  - key: search\n    name: Search\n    renamed_from: [find]\n\
         \x20   entry: { routes: ['/search'] }\n    success: search_done\n\
         \x20 - key: write\n    name: Write\n    entry: { routes: ['/write'] }\n",
    )
    .map
    .unwrap()
}

/// `event` by `who` on `path`, `days` days ago at `minute` past noon.
fn at(project: &str, days: i64, minute: u32, who: &str, event: &str, path: &str) -> Event {
    let day = Utc::now().date_naive() - Duration::days(days);
    let ts = day.and_hms_opt(12, minute, 0).unwrap().and_utc();
    Event {
        uuid: format!("{who}-{days}-{minute}-{event}"),
        project: project.into(),
        event: event.into(),
        distinct_id: who.into(),
        session_id: Some(format!("session-{who}-{days}")),
        timestamp: ts,
        received_at: ts,
        url: None,
        path: Some(path.into()),
        feature: None,
        role: None,
        account: None,
        plan: None,
        environment: "production".into(),
        release: Some(if days > 10 { "v1" } else { "v2" }.into()),
        flags: None,
        properties: "{}".into(),
    }
}

fn store(h: &impl openlens_engine::commands::Host, events: &[Event]) {
    let (mut w, _) = Writer::open(h.data_dir(), FlushPolicy::default()).unwrap();
    w.append(events).unwrap();
    w.flush().unwrap();
}

/// Forty days of use, one to three people a day. The last one meets an
/// error, the first one finishes a search.
fn use_of_the_app(project: &str) -> Vec<Event> {
    let mut all = Vec::new();
    for days in 1..=40 {
        for n in 0..=(days % 3) {
            let who = format!("user-{n}");
            all.push(at(project, days, 0, &who, "$identify", "/"));
            all.push(at(project, days, 1, &who, "$pageview", "/search"));
            if n == 0 {
                all.push(at(project, days, 2, &who, "search_done", "/search"));
            }
            if n == days % 3 {
                all.push(at(project, days, 3, &who, "$error", "/search"));
            }
        }
    }
    all
}

async fn trend(h: &TestHost, project: &str, measure: &str, feature: &str) -> Result<Trend, Error> {
    let given = |s: &str| (!s.is_empty()).then(|| s.to_owned());
    let input = TrendInput {
        project: project.into(),
        measure: given(measure),
        feature: given(feature),
    };
    GetTrend::run(h, &Caller::default(), input).await
}

#[tokio::test]
async fn a_trend_reads_closed_days_from_the_daily_tables_and_says_what_the_board_says() {
    let (mut h, p) = TestHost::new();
    let map = map();
    h.set_map(map.clone());
    store(&h, &use_of_the_app(&p.id));
    h.roll_up(&p.id, &day_features(Some((&map, 1)))).await;
    let reads = Reads::default();
    h.note_reads(&reads);

    let mut all = Vec::new();
    for measure in ["people", "sessions", "errors", "finished"] {
        all.push(trend(&h, &p.id, measure, "").await.unwrap().trend);
    }
    // By an older key of the feature.
    let search = trend(&h, &p.id, "", "find").await.unwrap();
    assert_eq!(search.feature, Some(("search".into(), "Search".into())));
    all.push(search.trend);

    let last = rollup::last_closed(Utc::now()).to_string();
    let of_events: Vec<_> = reads
        .take()
        .into_iter()
        .filter(|r| r.event_days.iter().any(|d| *d <= last))
        .map(|r| r.sql)
        .collect();
    assert!(of_events.is_empty(), "{of_events:#?}");

    let yesterday = (Utc::now().date_naive() - Duration::days(1)).to_string();
    for t in &all {
        assert_eq!(t.days.len(), t.earlier.len());
        assert_eq!(t.days.last().unwrap().day, yesterday);
        // Nobody came before the fortieth day.
        assert!(t.first().unwrap() > t.earlier[0].day.as_str(), "{t:?}");
        let releases = t.releases.as_ref().unwrap();
        assert!(releases.iter().any(|r| r.release == "v2"), "{releases:?}");
    }

    // The same days on the board: the same numbers.
    let f = Filters {
        window: Window::Rolling,
        ..Filters::default()
    };
    let q = openlens_engine::commands::Host::query(&h);
    let b = board(q, &p.id, &f, Some((&map, 1))).await.unwrap();
    let c = b.curves.as_ref().unwrap();
    let feature = c.features.iter().find(|x| x.key == "search").unwrap();
    let mut compared = 0;
    for (i, day) in c.series.iter().enumerate() {
        let of = |t: &openlens_engine::trend::DailyTrend| {
            t.days.iter().find(|x| x.day == day.day).map(|x| x.value)
        };
        let Some(people) = of(&all[0]) else { continue };
        compared += 1;
        assert_eq!(people, Some(day.users as f64), "{day:?}");
        assert_eq!(of(&all[1]), Some(Some(day.sessions as f64)), "{day:?}");
        assert_eq!(of(&all[2]), Some(day.error_rate()), "{day:?}");
        assert_eq!(of(&all[3]), Some(day.value.rate), "{day:?}");
        assert_eq!(of(&all[4]), Some(Some(feature.daily[i] as f64)), "{day:?}");
    }
    assert!(compared > 7, "{compared}");
}

#[tokio::test]
async fn a_trend_of_nothing_known_is_refused() {
    let (h, p) = TestHost::new();
    h.set_map(map());
    for (measure, feature) in [("", ""), ("distinct_id", ""), ("people", "nothing")] {
        let e = trend(&h, &p.id, measure, feature).await.unwrap_err();
        assert!(matches!(e, Error::Invalid(_)), "{e:?}");
    }
}

/// The text of a button can be somebody's name.
#[tokio::test]
async fn what_only_a_few_people_clicked_is_counted_and_not_named() {
    let (h, p) = TestHost::new();
    h.set_map(map());
    let click = |days, n, who: &str, text: &str, feature: Option<&str>| Event {
        feature: feature.map(Into::into),
        properties: format!(r#"{{"$tag":"button","$text":"{text}"}}"#),
        ..at(&p.id, days, n, who, "$click", "/team")
    };
    let mut all = Vec::new();
    for n in 0..5 {
        all.push(click(2, n, &format!("user-{n}"), "Save", None));
    }
    for n in 0..9 {
        all.push(click(3, n, "user-1", "Ada Lovelace", None));
        // One visitor, with another id every day.
        let id = format!("{}{n:020x}", openlens_event::daily_id::VISITOR);
        all.push(click(i64::from(n) + 1, 0, &id, "Grace Hopper", None));
    }
    all.push(click(2, 0, "user-1", "Go", Some("search")));
    store(&h, &all);
    let input = PageInput {
        project: p.id.clone(),
        path: "/team".into(),
    };
    let page = GetPage::run(&h, &Caller::default(), input).await.unwrap();
    let names: Vec<&str> = page.clicked.iter().map(|x| x.name.as_str()).collect();
    assert_eq!(names, ["Save", "search"]);
    assert_eq!(page.few, 2);
}

#[tokio::test]
async fn the_feedback_is_counted_with_its_themes_for_who_may_see_them_and_no_text() {
    let (h, p) = TestHost::new();
    h.set_map(map());
    let said = |n: u32| Event {
        properties: format!(r#"{{"$text":"planted {n}","$about":"search","$rating":2}}"#),
        ..at(&p.id, 1, n, &format!("user-{n}"), "$feedback", "/search")
    };
    let all: Vec<Event> = (0..3).map(said).collect();
    store(&h, &all);
    let meta = openlens_engine::commands::Host::meta(&h);
    let mut kept = feedback_themes::Store::default();
    let day = |days: i64| (Utc::now().date_naive() - Duration::days(days)).to_string();
    let texts = [
        (&all[0].uuid, day(1)),
        (&all[1].uuid, day(1)),
        (&all[2].uuid, day(80)),
    ]
    .map(|(uuid, day)| feedback_themes::Ref {
        uuid: uuid.clone(),
        day,
    })
    .to_vec();
    let theme = feedback_themes::Theme {
        id: "t1".into(),
        name: "Slow results".into(),
        texts,
    };
    let of = feedback_themes::FeatureThemes {
        themes: vec![theme],
        ..Default::default()
    };
    kept.features.insert("search".into(), of);
    feedback_themes::set(meta, &p.id, true).unwrap();
    feedback_themes::save(meta, &p.id, &kept).unwrap();

    let read = async |detail| {
        let caller = Caller {
            detail,
            ..Caller::default()
        };
        let input = FeedbackInput {
            project: p.id.clone(),
            feature: None,
        };
        GetFeedback::run(&h, &caller, input).await.unwrap()
    };
    let (viewer, admin) = (read(false).await, read(true).await);
    for f in [&viewer, &admin] {
        assert_eq!(f.total, 3);
        assert_eq!(f.features[0].name.as_deref(), Some("Search"));
        assert!(f.features[0].by_rating.contains(&(2, 3)), "{f:?}");
        let json = serde_json::to_string(f).unwrap();
        assert!(
            !json.contains("planted") && !json.contains("user-"),
            "{json}"
        );
    }
    assert_eq!(viewer.themes, Themes::Admins);
    assert!(viewer.features[0].themes.is_empty());
    assert_eq!(admin.themes, Themes::Given);
    // The text from before the days counted is not.
    assert_eq!(admin.features[0].themes, [("Slow results".to_owned(), 2)]);

    feedback_themes::set(meta, &p.id, false).unwrap();
    assert_eq!(read(true).await.themes, Themes::Off);
}
