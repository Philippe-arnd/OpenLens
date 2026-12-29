//! The releases read from the daily tables of closed days give the numbers
//! of the events (D-267): the days their states rest on, in zones off UTC,
//! and the board's releases table.
//!
//! The expected numbers are counted here, event by event: two answers of
//! the engine could share a mistake.

use std::collections::{BTreeMap, HashSet};
use std::path::Path;

use chrono::{DateTime, NaiveDate};
use chrono_tz::Tz;
use openlens_engine::ReleaseRow;
use openlens_engine::releases::{Releases, releases};
use openlens_query::DayFeatures;
use openlens_storage::rollup;

use super::churn_rollup::drop_events;
use super::*;

/// The closed days that hold events, up to the last one.
const DAYS: i64 = 14;
/// Of the team: counted in no environment that somebody else came to.
const TEAM: &str = "boss";
/// The visitors of [`PEOPLE`] who have an account.
const ACCOUNTS: [&str; 2] = ["late", "noon"];

/// Who comes on a day, and when (UTC). Midnight is at 22:00 or 23:00 in
/// Paris, at 18:30 in Kolkata, at 07:00 or 08:00 in Los Angeles: most
/// people cross one of these, or come just after.
const PEOPLE: [(&str, &[(u32, u32)]); 6] = [
    ("across-paris", &[(21, 30), (23, 30)]),
    ("late", &[(22, 30)]),
    ("across-kolkata", &[(18, 15), (18, 45)]),
    ("across-los-angeles", &[(6, 30), (8, 30)]),
    ("noon", &[(12, 0)]),
    (TEAM, &[(5, 0), (23, 45)]),
];

/// The first of the [`DAYS`]. Asked for once per test, which may run over
/// midnight.
fn first_day() -> NaiveDate {
    rollup::last_closed(Utc::now()) - Duration::days(DAYS - 1)
}

fn event(who: &str, name: &str, ts: DateTime<Utc>, release: &str) -> Event {
    Event {
        uuid: format!("{who}-{name}-{release}-{}", ts.timestamp()),
        project: "p".into(),
        event: name.into(),
        distinct_id: who.into(),
        session_id: None,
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
        properties: "{}".into(),
    }
}

/// `events` stored, and the accounts of `who`, who log in on a day that is
/// not rolled up.
fn store(root: &Path, events: &[Event], who: &[&str]) {
    let now = Utc::now() - Duration::minutes(30);
    let accounts: Vec<Event> = who
        .iter()
        .map(|who| Event {
            release: None,
            properties: if *who == TEAM {
                r#"{"$internal":true}"#
            } else {
                "{}"
            }
            .into(),
            ..event(who, "$identify", now, "")
        })
        .collect();
    let (mut w, _) = Writer::open(root, FlushPolicy::default()).unwrap();
    w.append(events).unwrap();
    w.append(&accounts).unwrap();
    w.flush().unwrap();
}

/// Make `table` for every closed day, and take their events away: what is
/// read of them then can only come from it.
async fn roll_up(root: &Path, first: NaiveDate, table: &str) {
    let q = QueryEngine::new(root, Limits::default());
    let days: Vec<NaiveDate> = (0..DAYS).map(|n| first + Duration::days(n)).collect();
    for d in &days {
        let made = q
            .rollup_day("p", &d.to_string(), Some(&[table]), &DayFeatures::default())
            .await
            .unwrap();
        assert!(rollup::write(root, "p", *d, rollup::erasures(root, "p"), &made).unwrap());
    }
    drop_events(root, &days);
}

/// Everyone on v1, then on v2 from noon of the seventh day, but for someone
/// who keeps an old tab open until the tenth. Each is away one day in four,
/// on days of their own, so a day taken for another shows. The team is alone
/// in staging, on v2 before the others.
fn visits(first: NaiveDate) -> Vec<Event> {
    let mut out = Vec::new();
    let shipped = first.and_hms_opt(12, 0, 0).unwrap().and_utc() + Duration::days(6);
    for (k, day) in first.iter_days().take(DAYS as usize).enumerate() {
        let at = |hour, minute| day.and_hms_opt(hour, minute, 0).unwrap().and_utc();
        for (i, (who, moments)) in PEOPLE.iter().enumerate() {
            if (k + i).is_multiple_of(4) {
                continue;
            }
            for (hour, minute) in *moments {
                let ts = at(*hour, *minute);
                let old = ts < shipped || (*who == "late" && k < 10);
                out.push(event(who, "$pageview", ts, if old { "v1" } else { "v2" }));
            }
        }
        if k > 2 {
            out.push(Event {
                environment: "staging".into(),
                ..event(TEAM, "$click", at(10, 0), "v2")
            });
        }
    }
    out
}

/// Per environment, release and day of a zone: its visitors, and the time of
/// its first event.
type Days = BTreeMap<(String, String, String), (usize, i64)>;

fn counted(events: &[Event], zone: Tz) -> Days {
    let mut days: BTreeMap<_, (HashSet<&str>, i64)> = BTreeMap::new();
    for e in events {
        let at = e.timestamp.timestamp();
        let key = (
            e.environment.clone(),
            e.release.clone().unwrap(),
            e.timestamp.with_timezone(&zone).date_naive().to_string(),
        );
        let day = days.entry(key).or_insert_with(|| (HashSet::new(), at));
        if e.distinct_id != TEAM || e.environment == "staging" {
            day.0.insert(&e.distinct_id);
        }
        day.1 = day.1.min(at);
    }
    days.into_iter()
        .map(|(key, (who, first))| (key, (who.len(), first)))
        .collect()
}

fn check(r: &Releases, events: &[Event], zone: Tz) {
    let want = counted(events, zone);
    let got: Days = r
        .daily
        .iter()
        .flat_map(|(env, days)| days.iter().map(move |d| (env, d)))
        .map(|(env, d)| {
            let key = (env.clone(), d.release.clone(), d.day.clone());
            (key, (d.visitors as usize, d.first))
        })
        .collect();
    let visitors = |days: &Days| -> Vec<_> {
        let count = |(key, (n, _)): (&(String, String, String), &(usize, i64))| (key.clone(), *n);
        days.iter().map(count).collect()
    };
    assert_eq!(visitors(&got), visitors(&want), "{zone}");
    // The first event of a day is exact in UTC. In another zone, it is an
    // event of that day, and the very first one of a release is exact.
    let mut seen = HashSet::new();
    for (key, (_, at)) in &got {
        let first = want[key].1;
        let day = DateTime::from_timestamp(*at, 0)
            .unwrap()
            .with_timezone(&zone);
        assert_eq!(day.date_naive().to_string(), key.2, "{zone} {key:?}");
        assert!(*at >= first, "{zone} {key:?}");
        if zone == chrono_tz::UTC || seen.insert((&key.0, &key.1)) {
            assert_eq!(*at, first, "{zone} {key:?}");
        }
    }
    assert_eq!(r.releases.len(), 3, "v1 and v2, and v2 in staging");
    for x in &r.releases {
        let of = || {
            events.iter().filter(|e| {
                e.environment == x.environment && e.release.as_ref() == Some(&x.release)
            })
        };
        let who: HashSet<&str> = of()
            .map(|e| e.distinct_id.as_str())
            .filter(|who| *who != TEAM)
            .collect();
        let users = who.iter().filter(|who| ACCOUNTS.contains(who)).count();
        assert_eq!(
            [x.users as usize, x.all_visitors as usize, x.events as usize],
            [users, who.len(), of().count()],
            "{zone} {} {}",
            x.environment,
            x.release
        );
    }
}

#[tokio::test]
async fn the_days_of_the_releases_count_as_the_events_do_in_every_zone() {
    let first = first_day();
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path();
    store(root, &visits(first), &[ACCOUNTS[0], ACCOUNTS[1], TEAM]);
    let read = |zone: Tz| async move {
        let q = QueryEngine::new(root, Limits::default());
        let r = releases(&q, "p", zone.name(), None, &[], &[])
            .await
            .unwrap();
        check(&r, &visits(first), zone);
        serde_json::to_value(&r).unwrap()
    };
    let zones = [
        chrono_tz::UTC,
        chrono_tz::Europe::Paris,
        chrono_tz::Asia::Kolkata,
        chrono_tz::America::Los_Angeles,
    ];
    let mut before = Vec::new();
    for zone in zones {
        before.push(read(zone).await);
    }
    roll_up(root, first, "person_day").await;
    for (zone, before) in zones.into_iter().zip(before) {
        assert_eq!(read(zone).await, before, "{zone}");
    }
}

/// The numbers of a line of the table.
#[derive(Debug, PartialEq)]
struct Line {
    release: String,
    users: i64,
    visitors: i64,
    sessions: i64,
    /// Mean length of the sessions that are no bounce, in seconds.
    secs: i64,
    bounces: i64,
    errored: i64,
}

fn line(r: &ReleaseRow) -> Line {
    let of_sessions = |share: f64| (share * r.sessions as f64).round() as i64;
    Line {
        release: r.release.clone(),
        users: r.users,
        visitors: r.all_visitors,
        sessions: r.sessions,
        secs: r.avg_secs.round() as i64,
        bounces: of_sessions(r.bounce_rate),
        errored: of_sessions(r.error_rate),
    }
}

/// Seven releases, one every two days, with the same visits, and someone who
/// still has the first one open on the last day.
fn seven_releases(first: NaiveDate) -> Vec<Event> {
    let mut out = Vec::new();
    let mut visit = |release: &str, who: &str, session: &str, moments: &[(&str, DateTime<Utc>)]| {
        for (name, ts) in moments {
            out.push(Event {
                session_id: Some(format!("{release}-{session}")),
                ..event(who, name, *ts, release)
            });
        }
    };
    let at = |day: i64, hour, minute| {
        let day = first + Duration::days(day);
        day.and_hms_opt(hour, minute, 0).unwrap().and_utc()
    };
    for n in 0..7 {
        let (day, release) = (2 * n, format!("r{}", n + 1));
        // An account for four minutes, another that leaves at once.
        let long = [("$pageview", at(day, 10, 0)), ("$click", at(day, 10, 4))];
        visit(&release, "ann", "long", &long);
        visit(&release, "bob", "short", &[("$pageview", at(day, 11, 0))]);
        // One session, a guest and then an account: it has a user and a
        // visitor, who are not the same.
        let guest = [("$pageview", at(day, 12, 0))];
        visit(&release, "a-guest", "shared", &guest);
        visit(&release, "ann", "shared", &[("$pageview", at(day, 12, 2))]);
        // Over midnight.
        let night = [
            ("$pageview", at(day, 23, 55)),
            ("$pageview", at(day + 1, 0, 5)),
        ];
        visit(&release, "carl", "night", &night);
        // Never logged in, and an error.
        let error = [
            ("$pageview", at(day + 1, 9, 0)),
            ("$error", at(day + 1, 9, 1)),
        ];
        visit(&release, &format!("visitor-{n}"), "error", &error);
    }
    let tab = [("$pageview", at(DAYS - 1, 15, 0))];
    visit("r1", "dora", "tab", &tab);
    out
}

#[tokio::test]
async fn the_releases_table_counts_as_the_events_do() {
    let first = first_day();
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path();
    let who = ["ann", "bob", "carl", "dora"];
    store(root, &seven_releases(first), &who);
    let table = |release: Option<&'static str>| async move {
        let f = Filters {
            release: release.map(Into::into),
            ..Filters::default()
        };
        let q = QueryEngine::new(root, Limits::default());
        board(&q, "p", &f, None).await.unwrap().detail.releases
    };
    let want: Vec<Line> = (3..=7)
        .rev()
        .map(|n| Line {
            release: format!("r{n}"),
            users: 3,
            visitors: 5,
            sessions: 5,
            secs: (240 + 120 + 600) / 3,
            bounces: 2,
            errored: 1,
        })
        .collect();
    let lines = |rows: &[ReleaseRow]| rows.iter().map(line).collect::<Vec<_>>();
    let since = |rows: &[ReleaseRow]| -> Vec<String> {
        rows.iter().map(|r| r.first_seen.clone()).collect()
    };
    let events = table(None).await;
    assert_eq!(lines(&events), want, "the latest five, not the ones in use");
    roll_up(root, first, "session_day").await;
    // Whatever release the board is filtered by.
    for release in [None, Some("r7")] {
        let rolled = table(release).await;
        assert_eq!(lines(&rolled), want, "{release:?}");
        assert_eq!(since(&rolled), since(&events), "{release:?}");
    }
}
