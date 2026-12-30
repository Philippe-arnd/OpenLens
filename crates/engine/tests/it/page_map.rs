//! One page's clicks, with the people behind them and how far they read
//! (#1438).

use openlens_engine::commands::pages::{ClickMapInput, GetClickMap, PageMap};
use openlens_engine::commands::{Caller, Command, Error, Host};
use openlens_engine::{Element, Window};
use openlens_event::daily_id;

use super::maintenance::TestHost;
use super::*;

/// `event` by `who` on `/pay`, `days` days ago at `minute` past noon.
pub(super) fn at(
    project: &str,
    days: i64,
    minute: u32,
    who: &str,
    event: &str,
    properties: String,
) -> Event {
    let day = Utc::now().date_naive() - Duration::days(days);
    let ts = day.and_hms_opt(12, minute, 0).unwrap().and_utc();
    Event {
        uuid: format!("{who}-{days}-{minute}-{event}"),
        project: project.into(),
        event: event.into(),
        distinct_id: who.into(),
        session_id: Some(format!("s-{who}-{days}")),
        timestamp: ts,
        received_at: ts,
        url: None,
        path: Some("/pay".into()),
        feature: None,
        role: None,
        account: None,
        plan: None,
        environment: "production".into(),
        release: None,
        flags: None,
        properties,
    }
}

fn click(text: &str, x: f64, y: i64) -> String {
    format!(r#"{{"$tag":"button","$text":"{text}","$x":{x},"$y":{y},"$vw":1280}}"#)
}

pub(super) fn store(h: &TestHost, events: &[Event]) {
    let (mut w, _) = Writer::open(h.data_dir(), FlushPolicy::default()).unwrap();
    w.append(events).unwrap();
    w.flush().unwrap();
}

async fn map(h: &TestHost, project: &str, window: Window) -> Result<PageMap, Error> {
    let input = ClickMapInput {
        project: project.into(),
        path: "/pay".into(),
        filters: Filters {
            window,
            ..Filters::default()
        },
        ..ClickMapInput::default()
    };
    GetClickMap::run(h, &Caller::default(), input).await
}

fn named<'a>(m: &'a PageMap, label: &str) -> &'a Element {
    let mut all = m.elements.iter();
    all.find(|e| e.spot.label == label).expect("the element")
}

#[tokio::test]
async fn an_element_has_its_people_its_place_and_the_page_how_far_they_read() {
    let (h, p) = TestHost::new();
    let mut all = Vec::new();
    for n in 0..10 {
        all.push(at(&p.id, 2, n, "ann", "$click", click("Pay", 0.5, 400)));
    }
    all.push(at(&p.id, 2, 0, "bob", "$click", click("Help", 0.9, 40)));
    all.push(at(&p.id, 3, 0, "cat", "$click", click("Help", 0.9, 60)));
    // From the keyboard: a click with no position.
    let keyboard = r#"{"$tag":"button","$text":"Skip"}"#;
    all.push(at(&p.id, 2, 20, "bob", "$click", keyboard.into()));
    // Today is not in a period of whole days.
    all.push(at(&p.id, 0, 0, "dan", "$click", click("Pay", 0.5, 400)));
    for (who, depth) in [("ann", 100), ("bob", 35), ("cat", 35)] {
        all.push(at(&p.id, 2, 30, who, "$pageview", "{}".into()));
        let scroll = format!(r#"{{"$depth":{depth}}}"#);
        all.push(at(&p.id, 2, 31, who, "$scroll", scroll));
    }
    store(&h, &all);
    let m = map(&h, &p.id, Window::DEFAULT_PAGE).await.unwrap();

    let (pay, help) = (named(&m, "Pay"), named(&m, "Help"));
    assert_eq!((pay.people, pay.spot.clicks), (1, 10));
    assert_eq!((help.people, help.spot.clicks), (2, 2));
    assert_eq!(pay.tag.as_deref(), Some("button"));
    let place = pay.at.unwrap();
    assert!((place.x - 0.5).abs() < 0.01 && place.y == 400, "{place:?}");
    let place = help.at.unwrap();
    assert!((40..=60).contains(&place.y), "{place:?}");
    assert!(named(&m, "Skip").at.is_none());

    let scroll = m.scroll.unwrap();
    assert_eq!((scroll.people, scroll.visits), (3, 3));
    assert_eq!(scroll.tenths.len(), 10);
    assert!(scroll.tenths.windows(2).all(|w| w[0] >= w[1]));
    assert!((scroll.tenths[2] - 1.0).abs() < 1e-9, "{scroll:?}");
    assert!((scroll.tenths[9] - 1.0 / 3.0).abs() < 1e-9, "{scroll:?}");

    // Nothing was recorded: that is not "no click failed".
    let dead = m.dead.unwrap();
    assert!(dead.elements.is_none() && dead.recordings == 0, "{dead:?}");
    assert!(dead.note.contains("No session was recorded"), "{dead:?}");
}

/// Somebody anonymous has another id every day: over several days, the
/// people are those of an average day (D-322).
#[tokio::test]
async fn with_anonymous_users_the_people_of_an_element_are_those_of_a_day() {
    let (mut h, p) = TestHost::new();
    let mut all = Vec::new();
    for day in 1..=5_i64 {
        let id = format!("{}{day:020x}", daily_id::USER);
        all.push(at(&p.id, day, 0, &id, "$pageview", "{}".into()));
        all.push(at(&p.id, day, 1, &id, "$click", click("Pay", 0.5, 400)));
    }
    store(&h, &all);
    let who = super::anonymous_users::identity(h.data_dir(), &p.id, &all).await;
    h.set_identity(who);
    let m = map(&h, &p.id, Window::DEFAULT_PAGE).await.unwrap();
    let pay = named(&m, "Pay");
    assert_eq!((pay.people, pay.spot.clicks), (1, 5));
    assert_eq!(m.scroll.unwrap().people, 1);
}

#[tokio::test]
async fn a_period_longer_than_the_clicks_are_read_for_is_refused() {
    let (h, p) = TestHost::new();
    let today = Utc::now().date_naive();
    let of = |days: i64| Window::Range {
        from: today - Duration::days(days),
        to: today - Duration::days(1),
    };
    assert!(map(&h, &p.id, of(30)).await.is_ok());
    let Err(Error::Invalid(why)) = map(&h, &p.id, of(31)).await else {
        panic!("31 days were read");
    };
    assert!(why.contains("30 days"), "{why}");
}

#[tokio::test]
async fn pages_show_scroll_depth_hotspots_and_rage_clicks() {
    let dir = tempfile::tempdir().unwrap();
    let (mut w, _) = Writer::open(dir.path(), FlushPolicy::default()).unwrap();
    let mut evs = Vec::new();
    for u in 0..10 {
        let user = format!("p{u}");
        let depth = if u < 3 { 95 } else { 30 };
        let rows = [
            ("$pageview", "{}".to_owned()),
            (
                "$click",
                r#"{"$tag":"button","$text":"Save draft"}"#.to_owned(),
            ),
            (
                "$click",
                if u < 2 {
                    r#"{"$tag":"button","$text":"Pay","$rage":true}"#.to_owned()
                } else {
                    r#"{"$tag":"a","$text":"Help"}"#.to_owned()
                },
            ),
            ("$scroll", format!(r#"{{"$depth":{depth}}}"#)),
        ];
        for (i, (name, props)) in rows.iter().enumerate() {
            let e = E {
                user: &user,
                role: "member",
                session: &user,
                event: name,
                mins_ago: 20 - i as i64,
                feature: None,
                release: "v1",
                props,
            };
            let mut ev = mk(&e, u * 10 + i);
            ev.path = Some("/checkout".into());
            evs.push(ev);
        }
    }
    w.append(&evs).unwrap();
    w.flush().unwrap();
    let q = QueryEngine::new(dir.path(), Limits::default());
    let pages = openlens_engine::pages(
        &q,
        "p",
        &openlens_engine::source(None),
        &Filters::default(),
        None,
    )
    .await
    .unwrap();
    let p = &pages[0];
    assert_eq!(
        (p.path.as_str(), p.views, p.all_visitors),
        ("/checkout", 10, 10)
    );
    assert_eq!(p.hotspots[0].label, "Save draft");
    assert!(p.hotspots.iter().any(|h| h.label == "Pay" && h.rage == 2));
    assert!(
        (p.reach_end - 0.3).abs() < 1e-9 && p.reach_half < 0.5,
        "3 of 10 reached the end"
    );
}
