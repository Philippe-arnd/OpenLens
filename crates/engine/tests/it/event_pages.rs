//! The pages of the event list: every event once, whatever the sort.

use super::*;

/// 23 events of one second and 7 others, by three people.
fn same_second() -> (tempfile::TempDir, QueryEngine) {
    let dir = tempfile::tempdir().unwrap();
    let (mut w, _) = Writer::open(dir.path(), FlushPolicy::default()).unwrap();
    let at = Utc::now() - Duration::hours(2);
    let evs: Vec<_> = (0..30)
        .map(|i| {
            let e = E {
                user: ["ana", "ben", "cleo"][i % 3],
                role: "member",
                session: "s",
                event: if i % 2 == 0 { "$pageview" } else { "saved" },
                mins_ago: 0,
                feature: None,
                release: "v1",
                props: "{}",
            };
            let later = if i < 23 { 0 } else { i as i64 };
            Event {
                timestamp: at + Duration::seconds(later),
                ..mk(&e, i)
            }
        })
        .collect();
    w.append(&evs).unwrap();
    w.flush().unwrap();
    let q = QueryEngine::new(dir.path(), Limits::default());
    (dir, q)
}

#[tokio::test]
async fn paging_shows_every_event_once_even_those_of_the_same_second() {
    let (_dir, q) = same_second();
    let f = Filters::default();
    for sort in [None, Some("event"), Some("person")] {
        let list = |eq: EventQuery| {
            let (q, f) = (&q, &f);
            async move { event_list(q, "p", f, None, &eq).await.unwrap() }
        };
        let base = EventQuery {
            sort: sort.map(str::to_owned),
            limit: 200,
            ..EventQuery::default()
        };
        let ids = |rows: &[openlens_engine::EventRow]| -> Vec<String> {
            rows.iter().map(|r| r.uuid.clone()).collect()
        };
        let all = ids(&list(base.clone()).await);
        assert_eq!(all.len(), 30);
        let mut paged = Vec::new();
        let mut eq = EventQuery { limit: 7, ..base };
        loop {
            let rows = list(eq.clone()).await;
            paged.extend(ids(&rows));
            let Some(last) = rows.last().filter(|_| paged.len() <= all.len()) else {
                break;
            };
            eq.before = Some(last.timestamp.clone());
            eq.before_id = Some(last.uuid.clone());
            eq.after = match sort {
                Some("event") => Some(last.event.clone()),
                Some(_) => Some(last.distinct_id.clone()),
                None => None,
            };
        }
        assert_eq!(paged, all, "{sort:?}");
    }
}

/// A person's page reads 90 days of events, without the ids it does not show.
#[tokio::test]
async fn the_events_of_a_person_are_read_without_their_ids() {
    let (_dir, q) = same_second();
    let q = q.failing_for_tests(&["uuid"]);
    let rows = openlens_engine::person_events(&q, "p", None, "ana", 200)
        .await
        .unwrap();
    assert_eq!(rows.len(), 10);
    assert!(rows.iter().all(|r| r.distinct_id == "ana"));
    assert!(rows.windows(2).all(|w| w[0].timestamp >= w[1].timestamp));
}

/// An event of `user` in the session of the same name, `hours` ago.
fn at(user: &str, name: &str, path: Option<&str>, release: &str, hours: i64) -> Event {
    let at = Utc::now() - Duration::hours(hours);
    let browser = if user == "ana" { "Firefox" } else { "Chrome" };
    let props = if name == "$pageview" {
        format!("{{\"$browser\":\"{browser}\"}}")
    } else {
        "{}".to_owned()
    };
    Event {
        uuid: format!("{user}-{name}-{hours}"),
        project: "p".into(),
        event: name.into(),
        distinct_id: user.into(),
        session_id: Some(format!("s-{user}")),
        timestamp: at,
        received_at: at,
        url: None,
        path: path.map(Into::into),
        feature: None,
        role: Some(if user == "ana" { "admin" } else { "member" }.into()),
        account: None,
        plan: None,
        environment: "production".into(),
        release: Some(release.into()),
        flags: None,
        properties: props,
    }
}

/// Two people over five days: three releases, the last one two days ago.
fn some_days() -> (tempfile::TempDir, QueryEngine) {
    let dir = tempfile::tempdir().unwrap();
    let (mut w, _) = Writer::open(dir.path(), FlushPolicy::default()).unwrap();
    let mut all = Vec::new();
    for hours in [1, 25, 49, 121] {
        let release = if hours < 50 { "v2" } else { "v1" };
        all.push(at(
            "ana",
            "$pageview",
            Some("/Settings/team"),
            release,
            hours,
        ));
        all.push(at("ben", "$pageview", Some("/home"), release, hours));
        all.push(at("ben", "saved", Some("/settings"), release, hours));
        all.push(at("ben", "$click", None, release, hours));
    }
    w.append(&all).unwrap();
    w.flush().unwrap();
    let q = QueryEngine::new(dir.path(), Limits::default());
    (dir, q)
}

/// The total of the numbers is the number of lines of the list, all its
/// pages read, whatever is asked.
#[tokio::test]
async fn the_total_is_the_number_of_lines_of_every_page_for_each_filter() {
    let (_dir, q) = some_days();
    let of = |v: &str| Some(v.to_owned());
    let any = EventQuery::default;
    let role = Filters {
        role: of("admin"),
        ..Filters::default()
    };
    let release = Filters {
        release: of("v1"),
        ..Filters::default()
    };
    let asked = [
        ("nothing", Filters::default(), any()),
        ("role", role, any()),
        ("release", release, any()),
        (
            "event",
            Filters::default(),
            EventQuery {
                event: of("saved"),
                ..any()
            },
        ),
        (
            "family",
            Filters::default(),
            EventQuery {
                family: of("custom"),
                ..any()
            },
        ),
        (
            "other",
            Filters::default(),
            EventQuery {
                family: of("other"),
                ..any()
            },
        ),
        (
            "person",
            Filters::default(),
            EventQuery {
                person: of("ana"),
                ..any()
            },
        ),
        (
            "path",
            Filters::default(),
            EventQuery {
                path: of("/settings"),
                ..any()
            },
        ),
        (
            "browser",
            Filters::default(),
            EventQuery {
                browser: of("Chrome"),
                ..any()
            },
        ),
        (
            "search",
            Filters::default(),
            EventQuery {
                search: of("/settings"),
                ..any()
            },
        ),
        (
            "days",
            Filters::default(),
            EventQuery {
                days: Some(2),
                ..any()
            },
        ),
    ];
    let mut totals = Vec::new();
    for (what, f, eq) in asked {
        let period = f.period(&q, "p", eq.days.unwrap_or(30)).await.unwrap();
        let said = openlens_engine::events_summary::events_summary(&q, "p", &f, None, &eq, period);
        let said = said.await.unwrap();
        let mut lines = 0;
        let mut page = EventQuery { limit: 3, ..eq };
        loop {
            let rows = event_list(&q, "p", &f, None, &page).await.unwrap();
            lines += rows.len() as i64;
            let Some(last) = rows.last().filter(|_| lines < 100) else {
                break;
            };
            page.before = Some(last.timestamp.clone());
            page.before_id = Some(last.uuid.clone());
        }
        assert_eq!(said.total, lines, "{what}");
        let days: i64 = said.days.iter().map(|d| d.count).sum();
        assert_eq!(days, said.total, "{what}");
        totals.push((what, said.total));
    }
    let total = |of: &str| totals.iter().find(|(w, _)| *w == of).unwrap().1;
    // Each filter kept something, and none but these keeps everything.
    for (what, n) in &totals {
        assert_eq!(*n == 0, *what == "other", "{what}");
        assert_eq!(*n == total("nothing"), *what == "nothing", "{what}");
    }
    // The browser holds for the events of the session that do not name it.
    assert_eq!(total("browser"), total("nothing") - total("person"));
    // The search takes capitals or not, the page filter as before does not.
    assert!(total("search") > total("path"));
}

/// The search is an event, a person, or a part of an address.
#[tokio::test]
async fn one_text_finds_an_event_a_person_or_a_page() {
    let (_dir, q) = some_days();
    let find = async |text: &str| {
        let eq = EventQuery {
            search: Some(text.into()),
            limit: 200,
            ..EventQuery::default()
        };
        let f = Filters::default();
        event_list(&q, "p", &f, None, &eq).await.unwrap()
    };
    let all = |rows: &[openlens_engine::EventRow],
               ok: &dyn Fn(&openlens_engine::EventRow) -> bool| {
        !rows.is_empty() && rows.iter().all(ok)
    };
    assert!(all(&find("saved").await, &|r| r.event == "saved"));
    assert!(all(&find("ana").await, &|r| r.distinct_id == "ana"));
    let page = find("TEAM").await;
    assert!(all(&page, &|r| r.path.as_deref() == Some("/Settings/team")));
    // It applies while it is typed: a part finds, in capitals or not.
    assert!(all(&find("SAV").await, &|r| r.event == "saved"));
    assert!(all(&find("An").await, &|r| {
        let path = r.path.as_deref().unwrap_or_default();
        [r.event.as_str(), &r.distinct_id, path]
            .iter()
            .any(|x| x.to_lowercase().contains("an"))
    }));
    assert!(find("no such thing").await.is_empty());
    // Every line has the browser of its session.
    let clicks = find("$click").await;
    assert!(all(&clicks, &|r| r.browser.as_deref() == Some("Chrome")));
}

/// Every day of the period is there, and the release counts from its first
/// event.
#[tokio::test]
async fn the_days_without_an_event_are_zero_and_the_release_is_the_last_one() {
    let (_dir, q) = some_days();
    let (f, eq) = (Filters::default(), EventQuery::default());
    let read = async |f: &Filters, days| {
        let period = f.period(&q, "p", days).await.unwrap();
        openlens_engine::events_summary::events_summary(&q, "p", f, None, &eq, period)
            .await
            .unwrap()
    };
    let s = read(&f, 30).await;
    assert_eq!(s.days.first().unwrap().day, s.period.from);
    assert_eq!(s.days.last().unwrap().day, s.period.to);
    assert_eq!(s.days.len(), 31, "30 days of 24 hours touch 31 days");
    assert_eq!(s.days.iter().filter(|d| d.count > 0).count(), 4);
    let release = s.release.as_ref().unwrap();
    assert_eq!(release.release, "v2");
    // Three of the four hours came with it.
    assert_eq!(s.since_release, Some(s.total / 4 * 3));
    // Both releases were there before the last day.
    let last = read(&f, 1).await;
    assert_eq!((last.release, last.since_release), (None, None));
}

/// A day that the events no longer cover is absent, not zero.
#[tokio::test]
async fn a_day_out_of_the_retention_is_absent() {
    let (_dir, q) = some_days();
    let f = Filters::default();
    let period = f.period(&q, "p", 500).await.unwrap();
    let from = period.from.clone();
    let eq = EventQuery::default();
    let s = openlens_engine::events_summary::events_summary(&q, "p", &f, None, &eq, period)
        .await
        .unwrap();
    assert!(s.days.first().unwrap().day > from);
    assert!(s.days.len() < 500);
}
