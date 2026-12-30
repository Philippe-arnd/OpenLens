//! The numbers of people of an app whose users may be measured anonymously
//! (#1234, D-322). Somebody signed in and anonymous is `cku_<hash>` for one
//! UTC day, a visitor `ck_<hash>`, with the same hash for the same browser.

use std::path::Path;
use std::sync::Arc;

use chrono::{Datelike, Duration, Utc};
use openlens_engine::commands::releases::{ReleaseReport, ReportInput};
use openlens_engine::commands::{Caller, Command, Host, tickets};
use openlens_engine::rules::replay::replay;
use openlens_engine::{Filters, History, board, feature_context, goals, population};
use openlens_event::Event;
use openlens_query::{IdentityRows, IdentitySource, Limits, QueryEngine};

use super::alert_rules::{set, tick, view};
use super::churn_rollup::rolled_copy;
use super::lifecycle::{ev, store};
use super::maintenance::TestHost;
use super::reach::{Server, USERS, events};
use super::users_rule::{
    Kind, Mixed, in_an_experiment, map, mixed, people, search_health, surfaces,
};

pub(super) const VISITOR: &str = "ck_";
pub(super) const USER: &str = "cku_";

/// The id of the browser `n` for one day.
pub(super) fn id(kind: &str, n: i64) -> String {
    format!("{kind}{n:020x}")
}

/// Who is identified in `project`, and that its first anonymous user came
/// with the first of `evs`, as the server keeps it at ingestion.
pub(super) async fn identity(root: &Path, project: &str, evs: &[Event]) -> IdentitySource {
    let files = QueryEngine::new(root, Limits::default());
    let first = evs.iter().map(|e| e.timestamp).min().unwrap();
    let rows = IdentityRows {
        anonymous_since: Some(first.timestamp()),
        ..files.identity_from_files(project).await.unwrap()
    };
    IdentitySource(Arc::new(move |_: &str| Ok(Some(rows.clone()))))
}

/// A host on `dir`, which holds `evs` of an app with anonymous users.
async fn host_on(dir: tempfile::TempDir, evs: &[Event]) -> Mixed {
    let who = identity(dir.path(), "p", evs).await;
    let q = QueryEngine::new(dir.path(), Limits::default()).with_identity(who);
    Mixed::of(dir, q)
}

pub(super) async fn host(evs: &[Event]) -> Mixed {
    host_on(store(evs).0, evs).await
}

/// Everything in one second, `days` ago, in the same order: no UTC day
/// splits it.
fn within_a_second(evs: &mut [Event], days: i64) {
    let now = Utc::now();
    let at = now - Duration::seconds(3) - Duration::days(days);
    for e in evs {
        e.timestamp = at - (now - e.timestamp) / 6_000;
        e.received_at = e.timestamp;
    }
}

/// `n` people who came in the browsers `from`, `from + 1`…
fn in_browsers(kind: &str, n: Kind, from: i64) -> Vec<Event> {
    let mut evs = people(&format!("browser{kind}"), n, None);
    for e in &mut evs {
        let i: i64 = e.distinct_id.rsplit('-').next().unwrap().parse().unwrap();
        e.distinct_id = id(kind, from + i);
    }
    evs
}

/// One day with `detailed` people, 8 anonymous users, 24 visitors, the team
/// and `$server`. The browser of a team member who is anonymous sends the
/// mark of a visitor, so two of the visitors can be of the team; the id of
/// another one is the app's own, and only looks like an anonymous user's.
fn a_day(detailed: Kind) -> Vec<Event> {
    let visitors = Kind {
        came: 24,
        used: 20,
        done: 11,
    };
    let anonymous = Kind {
        came: 8,
        used: 7,
        done: 3,
    };
    let mut evs = mixed(detailed, visitors);
    for e in &mut evs {
        if let Some(n) = e.distinct_id.strip_prefix("anon-") {
            e.distinct_id = match n.parse::<i64>().unwrap() {
                0 => "cku_17".into(),
                n => id(VISITOR, 1_000 + n),
            };
        }
    }
    evs.extend(in_browsers(USER, anonymous, 1));
    within_a_second(&mut evs, 0);
    in_an_experiment(&mut evs);
    evs
}

/// The numbers of a day count both kinds of users, on every surface: the 4
/// in detail and the 8 anonymous ones are the 12 of the test without the
/// mode, `every_surface_counts_the_same_users`.
#[tokio::test]
async fn a_day_counts_the_users_in_detail_and_the_anonymous_ones() {
    let detailed = Kind {
        came: 4,
        used: 3,
        done: 1,
    };
    let s = surfaces(&host(&a_day(detailed)).await).await;
    s.are(12, 10, 4, 36);
    assert_eq!(s.known, 4, "known from one day to the next");
}

/// The first person who shares detailed usage does not end the count of the
/// others: every number of the day goes up by one.
#[tokio::test]
async fn one_more_user_in_detail_lowers_no_number_of_the_day() {
    let one = Kind {
        came: 1,
        used: 1,
        done: 1,
    };
    let after = a_day(one);
    let mut before = after.clone();
    before.retain(|e| e.distinct_id != "user-0" && e.distinct_id != "linked");
    assert!(before.len() < after.len());

    let s = surfaces(&host(&before).await).await;
    s.are(8, 7, 3, 32);
    assert_eq!(s.known, 0);
    let s = surfaces(&host(&after).await).await;
    s.are(9, 8, 4, 33);
    assert_eq!(s.known, 1);
}

/// The same people for ten days: one in detail, 5 anonymous users and 3
/// visitors, and one of the anonymous users starts each day logged out.
fn ten_days() -> Vec<Event> {
    let one = Kind {
        came: 1,
        used: 1,
        done: 1,
    };
    let (anonymous, visitors) = (
        Kind {
            came: 5,
            used: 5,
            done: 2,
        },
        Kind {
            came: 4,
            used: 4,
            done: 3,
        },
    );
    let mut evs = Vec::new();
    for day in 0..10 {
        // New browsers each day, as far as the server can tell.
        let browsers = day * 1_000;
        let mut today = people("user", one, Some("{}"));
        today.extend(in_browsers(USER, anonymous, browsers + 3));
        today.extend(in_browsers(VISITOR, visitors, browsers));
        within_a_second(&mut today, day);
        for e in &mut today {
            e.uuid = format!("{}-{day}", e.uuid);
            e.session_id = e.session_id.as_ref().map(|s| format!("{s}-{day}"));
        }
        evs.extend(today);
    }
    in_an_experiment(&mut evs);
    evs
}

/// Over several days, a number of people is the average of its days, from
/// the events and from the daily tables: the same as today's, not 51 users.
/// What follows people counts the one who can be, and says so.
#[tokio::test]
async fn several_days_are_the_average_of_the_days() {
    let evs = ten_days();
    let (dir, _) = store(&evs);
    let (rolled, _) = rolled_copy(dir.path()).await;
    for (from, dir) in [("events", dir), ("daily tables", rolled)] {
        let host = host_on(dir, &evs).await;
        surfaces(&host).await.are(6, 6, 3, 9);

        let (q, m, f) = (&host.query, map(), Filters::default());
        let b = board(q, "p", &f, Some((&m, 1))).await.unwrap();
        assert_eq!((b.users.dau, b.users.known), (6, 1), "{from}");
        // Somebody who comes every day: 1 of 1, not 1 of 6.
        assert!((b.users.stickiness - 1.0).abs() < 1e-9, "{:?}", b.users);
        let d = openlens_engine::digest(q, "p", Some((&m, 1)), &openlens_engine::Week::default())
            .await
            .unwrap();
        assert_eq!((d.users.now, d.users.before), (6, 6), "{from}");
        assert_eq!((d.visitors.now, d.visitors.before), (9, 9), "{from}");

        let p = population::of(q, "p", "production").await.unwrap();
        assert_eq!(p.people, Some(1), "{from}");
        let share = p.share_of_daily_users.unwrap();
        assert!((share - 1.0 / 6.0).abs() < 1e-9, "{share}");
        assert_eq!(b.population.as_ref(), Some(&p), "the board says the same");
        assert_eq!(d.population.as_ref(), Some(&p), "and the digest");
    }
}

/// 4 new anonymous users a day for ten days; `kind` says what those of a day
/// did, today being 0.
pub(super) fn four_a_day(kind: impl Fn(i64) -> Kind) -> Vec<Event> {
    let mut evs = Vec::new();
    for day in 0..10 {
        let mut today = in_browsers(USER, kind(day), day * 1_000);
        within_a_second(&mut today, day);
        for e in &mut today {
            e.uuid = format!("{}-{day}", e.uuid);
            e.session_id = e.session_id.as_ref().map(|s| format!("{s}-{day}"));
        }
        evs.extend(today);
    }
    evs
}

/// A share is made from the days, before their average is rounded to whole
/// people: a feature that one of 4 people used on one day of ten has 1 user
/// in 40 of a day, not 1 in 4. The same on its page and on the board.
#[tokio::test]
async fn a_feature_used_once_in_ten_days_keeps_its_small_share() {
    let evs = four_a_day(|day| Kind {
        came: 4,
        used: usize::from(day == 0),
        done: 0,
    });
    let host = host(&evs).await;
    let h = search_health(&host).await;
    let u = &h.measures.use_;
    assert_eq!((u.users, u.active), (1, 4), "of an average day");
    assert_eq!(u.share, Some(0.025));
    let role = &h.roles[0];
    assert_eq!((role.users, role.active), (1, 4));
    assert_eq!(role.share, Some(0.025));

    let (m, f) = (map(), Filters::default());
    let b = board(&host.query, "p", &f, Some((&m, 1))).await.unwrap();
    let search = b.features.iter().find(|x| x.key == "search").unwrap();
    assert_eq!((search.users, b.users.mau), (1, 4));
    assert_eq!(search.share, Some(0.025));
}

/// The same for the success of a feature: on the board, in map health, in
/// the value that says whether a goal is reached, and on the feature's page
/// per flag and per release.
#[tokio::test]
async fn a_success_reached_once_in_ten_days_keeps_its_small_rate() {
    let mut evs = four_a_day(|day| Kind {
        came: 4,
        used: 4,
        done: usize::from(day == 0),
    });
    in_an_experiment(&mut evs);
    let host = host(&evs).await;
    let (m, f) = (map(), Filters::default());
    let b = board(&host.query, "p", &f, Some((&m, 1))).await.unwrap();
    let search = b.features.iter().find(|x| x.key == "search").unwrap();
    assert_eq!((search.users, search.completed_users), (4, 1));
    assert_eq!(search.success_rate, Some(0.025));
    let (goal, _) = goals::kpi_values(&b, "success:search");
    assert_eq!(goal, search.success_rate, "a goal reads the same");
    let h = openlens_engine::map_health(&host.query, "p", &m, &f)
        .await
        .unwrap();
    let row = h.features.iter().find(|x| x.key == "search").unwrap();
    assert_eq!(row.success_rate, search.success_rate, "and map health");
    let ctx = feature_context(&host.query, "p", &m, &History::default(), &f, "search")
        .await
        .unwrap()
        .unwrap();
    assert_eq!((ctx.flags[0].users, ctx.flags[0].success_users), (4, 1));
    assert_eq!(ctx.flags[0].success_rate, Some(0.025), "per flag");
    assert_eq!(ctx.releases[0].success_rate, Some(0.025), "per release");
}

/// A setup is done once and the feature after it is used for days: who went
/// on, and who skipped the setup, are read among the people measured in
/// detail, over the 30 days (D-340). Somebody anonymous is in neither, and
/// one day alone would say that everyone skipped it.
#[tokio::test]
async fn a_step_done_once_is_not_skipped_by_who_came_back() {
    let mut evs = Vec::new();
    for day in 0..6 {
        let anonymous = id(USER, day * 1_000);
        let mut today: Vec<Event> = ["set-up", "skipped", anonymous.as_str()]
            .into_iter()
            .map(|who| ev(who, "$click", &format!("s-{who}-{day}"), 1, "/write", "{}"))
            .collect();
        if day == 5 {
            for who in ["set-up", "left"] {
                today.push(ev(who, "$click", &format!("s-{who}"), 2, "/setup", "{}"));
            }
        }
        within_a_second(&mut today, day);
        for e in &mut today {
            e.uuid = format!("{}-{day}", e.uuid);
        }
        evs.extend(today);
    }
    for who in ["set-up", "skipped", "left"] {
        evs.push(ev(who, "$identify", &format!("s-{who}"), 1, "/", "{}"));
    }
    let m = openlens_featuremap::parse(
        "features:\n  - key: setup\n    name: Setup\n    entry: {routes: ['/setup']}\n  \
         - key: write\n    name: Write\n    requires: [setup]\n    entry: {routes: ['/write']}\n",
    );
    let (m, f) = (m.map.unwrap(), Filters::default());
    let (dir, _) = store(&evs);
    let features = openlens_engine::rollups::day_features(Some((&m, 1)));
    let (rolled, _) = super::churn_rollup::rolled_with(dir.path(), None, &features).await;
    for (from, dir) in [("events", dir), ("daily tables", rolled)] {
        let host = host_on(dir, &evs).await;
        let reads = openlens_query::Reads::default();
        let q = host.query.noting(&reads);
        let h = openlens_engine::map_health_in(&q, "p", &m, Some(1), &f)
            .await
            .unwrap();
        // Two such counts in one query hold everybody in memory.
        let all = reads.take();
        let uses = all.iter().find(|r| r.sql.contains("sum(events) AS n"));
        let sql = &uses.unwrap().sql;
        assert_eq!(sql.matches("count(DISTINCT").count(), 1, "{from}: {sql}");
        let rung = &h.ladder[0];
        assert_eq!(
            (rung.from_users, rung.reached, rung.skipped),
            (2, 1, 1),
            "{from}"
        );
        let finding = h.findings.iter().find(|x| x.kind == "requires").unwrap();
        assert!(finding.evidence.starts_with("1 of 2 users"), "{finding:?}");
        assert!(finding.evidence.contains("share detailed usage"));
    }
}

/// Two releases. `v1` had 4 people on each of two days. `v2` had 6 on its
/// first day, nobody on the next and 1 today, each with the same error.
fn uneven_days() -> Vec<Event> {
    let mut evs = Vec::new();
    for (day, came, release) in [(9, 4, "v1"), (8, 4, "v1"), (2, 6, "v2"), (0, 1, "v2")] {
        let all = Kind {
            came,
            used: came,
            done: came,
        };
        let mut today = in_browsers(USER, all, day * 1_000);
        if release == "v2" {
            let mut errors = today.clone();
            errors.retain(|e| e.event == "$click");
            for e in &mut errors {
                e.uuid.push_str("-error");
                e.event = "$error".into();
                e.properties = r#"{"$message":"boom"}"#.into();
            }
            today.extend(errors);
        }
        within_a_second(&mut today, day);
        for e in &mut today {
            e.uuid = format!("{}-{day}", e.uuid);
            e.session_id = e.session_id.as_ref().map(|s| format!("{s}-{day}"));
            e.release = Some(release.into());
        }
        evs.extend(today);
    }
    evs
}

/// A release and an error are divided by the UTC days from their first to
/// their last event, both counted whole, a day without anybody included: 7
/// people over 3 days are 2, not 7 over the 10 days of the project, nor over
/// the 2 days when somebody came. The same on every surface.
#[tokio::test]
async fn a_release_and_an_error_are_averaged_over_their_own_days() {
    let host = host(&uneven_days()).await;
    let (q, m, f) = (&host.query, map(), Filters::default());

    let list = openlens_engine::releases::releases(q, "p", "UTC", None, &[], &[])
        .await
        .unwrap();
    let rows = openlens_engine::breakdown(q, "p", Some(&m), &f, "release")
        .await
        .unwrap();
    for (release, users) in [("v1", 4), ("v2", 2)] {
        let r = list.releases.iter().find(|r| r.release == release).unwrap();
        assert_eq!((r.users, r.all_visitors), (users, users), "{release}");
        let r = rows.iter().find(|r| r.value.as_deref() == Some(release));
        let r = r.unwrap();
        assert_eq!((r.users, r.all_visitors), (users, users), "{release}");
    }
    // The change is the one of the averages, 4 then 7/3, and not of the whole
    // numbers shown: 42% fewer and not 50% (#1277).
    let change = |release: &str| {
        let r = list.releases.iter().find(|r| r.release == release);
        r.unwrap().users_change
    };
    assert_eq!(change("v1"), None);
    let v2 = change("v2").unwrap();
    assert!((v2 - (7.0 / 3.0 - 4.0) / 4.0).abs() < 1e-9, "{v2}");

    let b = board(q, "p", &f, Some((&m, 1))).await.unwrap();
    let v2 = b
        .detail
        .releases
        .iter()
        .find(|r| r.release == "v2")
        .unwrap();
    assert_eq!((v2.users, v2.all_visitors), (2, 2), "the board");
    let input = ReportInput {
        project: "p".into(),
        release: "v2".into(),
        ..ReportInput::default()
    };
    let report = ReleaseReport::run(&host, &Caller::default(), input)
        .await
        .unwrap();
    assert_eq!(report.current.users, 2, "the release report");

    let src = openlens_engine::source(Some(&m));
    let groups = openlens_engine::error_groups(q, "p", &src, &f)
        .await
        .unwrap();
    assert_eq!(groups.len(), 1, "{groups:?}");
    assert_eq!((groups[0].users, groups[0].sessions), (2, 7));
    assert_eq!(groups[0].releases, [("v2".to_owned(), 2)]);
}

/// A ticket is read away from the pages, so it says itself that its number
/// of people is an average, in the same words. Without anybody anonymous it
/// says nothing of it.
#[tokio::test]
async fn a_ticket_says_that_its_people_are_those_of_an_average_day() {
    let evs = uneven_days();
    let in_the_mode = host(&evs).await;
    let (dir, q) = store(&evs);
    let without = Mixed::of(dir, q);
    let src = openlens_engine::source(Some(&map()));
    for (host, users) in [(in_the_mode, 2), (without, 7)] {
        let f = Filters::default();
        let groups = openlens_engine::error_groups(&host.query, "p", &src, &f)
            .await
            .unwrap();
        let p = host.project("p").await.unwrap();
        let subject = &groups[0].fingerprint;
        let d = tickets::draft(&host, &p, "error", subject, "", None)
            .await
            .unwrap();
        let line = format!("- {users} users, 7 sessions, 7 times in 30 days\n");
        assert!(d.markdown.contains(&line), "{}", d.markdown);
        let note = population::of(&host.query, "p", "production").await;
        match note {
            Some(p) => assert!(d.markdown.contains(&p.note), "{}", d.markdown),
            None => assert!(!d.markdown.contains("anonymous"), "{}", d.markdown),
        }
        assert_eq!(users == 2, d.markdown.contains("the average of its days"));
    }
}

/// What somebody anonymous pays is in the totals. The numbers of a person
/// (payers, revenue per user) take the people measured in detail and what
/// they paid: 1 payer and not 21 or 51, 100 a person and not 600.
#[tokio::test]
async fn an_anonymous_payment_is_in_the_total_and_in_no_number_of_a_person() {
    let mut evs = ten_days();
    for e in &mut evs {
        if e.event == "search_done" {
            e.properties = r#"{"revenue":10,"currency":"EUR"}"#.into();
        }
    }
    let host = host(&evs).await;
    let r = openlens_engine::revenue(&host.query, "p", Some(&map()), &Filters::default())
        .await
        .unwrap()
        .unwrap();
    let eur = &r.totals[0];
    assert_eq!(
        (eur.currency.as_str(), eur.orders, eur.payers),
        ("EUR", 60, 1)
    );
    assert!((eur.total - 600.0).abs() < 1e-9, "{eur:?}");
    assert!((eur.per_active_user - 100.0).abs() < 1e-9, "{eur:?}");
}

/// An alert rule on active users reads the average too: a rule under 5
/// would else never hold, and one over 10 always.
#[tokio::test]
async fn a_rule_counts_the_users_of_an_average_day() {
    let (mut h, p) = TestHost::new();
    let mut evs = ten_days();
    for e in &mut evs {
        e.project = p.id.clone();
    }
    super::alert_rules::store(&h, &evs);
    h.set_identity(identity(h.data_dir(), &p.id, &evs).await);
    let fields = serde_json::json!({"measure": "active_users", "window_minutes": 2_880,
        "condition": "below", "value": 1});
    set(&h, &p, "users", fields).await.unwrap();
    tick(&h, &p, Utc::now()).await;
    let check = view(&h, &p, "users").await.check.unwrap();
    assert_eq!(check.value, Some(6.0), "{check:?}");
}

/// The visitors of a channel are those of an average day, without the one who
/// signed in the same day, and the signup rate stays made from all of them.
#[tokio::test]
async fn the_visitors_of_a_channel_are_those_of_an_average_day() {
    let mut evs = Vec::new();
    for day in 0..3 {
        // Each day three visitors, of whom the third signs in as the first
        // of two anonymous users.
        let browsers = day * 1_000;
        let ids = [
            (VISITOR, 1),
            (VISITOR, 2),
            (VISITOR, 3),
            (USER, 3),
            (USER, 4),
        ]
        .map(|(kind, n)| id(kind, browsers + n));
        let mut today: Vec<Event> = (ids.iter().map(String::as_str))
            .chain(["user-0"])
            .map(|who| {
                let session = format!("s-{who}-{day}");
                ev(
                    who,
                    "$pageview",
                    &session,
                    1,
                    "/",
                    r#"{"$channel":"search"}"#,
                )
            })
            .collect();
        within_a_second(&mut today, day);
        for e in &mut today {
            e.uuid = format!("{}-{day}", e.uuid);
        }
        evs.extend(today);
    }
    evs.push(ev("user-0", "$identify", "s-user-0", 1, "/", "{}"));
    let host = host(&evs).await;
    let f = Filters::default();
    let touch = openlens_engine::Touch::First;
    let rows = openlens_engine::acquisition(&host.query, "p", None, &f, "channel", touch)
        .await
        .unwrap();
    let [row] = rows.as_slice() else {
        panic!("one channel: {rows:?}");
    };
    assert_eq!((row.value.as_str(), row.users), ("search", 1), "{row:?}");
    assert_eq!((row.visitors, row.visitor_days), (2, 6), "{row:?}");
    assert_eq!(row.signed_up, 1, "{row:?}");
    assert!((row.signup_rate - 1.0 / 7.0).abs() < 1e-9, "{row:?}");
}

/// The Live page reads 30 minutes, which can hold midnight UTC: somebody in
/// detail who was there before and after it is one visitor. The clock of the
/// second event is a day ahead, so the test does not wait for midnight.
#[tokio::test]
async fn live_counts_once_who_stays_past_midnight() {
    let anonymous = id(USER, 1);
    let page = |who: &str| ev(who, "$pageview", &format!("s-{who}"), 1, "/", "{}");
    let mut evs = vec![page(&anonymous), page("user-0"), page("user-0")];
    evs[2].timestamp += Duration::days(1);
    evs[2].uuid.push_str("-late");
    evs.push(ev("user-0", "$identify", "s-user-0", 1, "/", "{}"));
    let host = host(&evs).await;
    let live = openlens_engine::live(&host.query, "p", None, &Filters::default())
        .await
        .unwrap();
    assert_eq!((live.users_30m, live.all_visitors_30m), (2, 2));
    assert_eq!((live.pages[0].1, live.pages[0].2), (2, 2));
}

/// A host of the project `shop`, which holds `evs` and has anonymous users
/// when `mode` says so.
pub(super) async fn shop(evs: &[Event], mode: bool) -> (TestHost, openlens_meta::Project) {
    let (mut h, p) = TestHost::new();
    let mut evs = evs.to_vec();
    for e in &mut evs {
        e.project = p.id.clone();
    }
    super::alert_rules::store(&h, &evs);
    if mode {
        h.set_identity(identity(h.data_dir(), &p.id, &evs).await);
    }
    (h, p)
}

/// The last 24 hours hold two UTC days, and somebody anonymous has an id in
/// each: a rule over a day counts the fuller of the two, at any hour, live
/// and replayed. Each id counts once in an app without anonymous users.
#[tokio::test]
async fn a_rule_over_a_day_counts_nobody_twice() {
    let midnight = Utc::now().date_naive().and_time(chrono::NaiveTime::MIN);
    let midnight = midnight.and_utc() - Duration::days(1);
    let mut evs = Vec::new();
    for day in 0..10 {
        for hour in [6, 18] {
            for n in 0..5 {
                let mut e = ev(&id(USER, day * 1_000 + n), "$pageview", "", 0, "/", "{}");
                e.uuid = format!("{day}-{hour}-{n}");
                e.session_id = Some(format!("{day}-{n}"));
                e.timestamp = midnight + Duration::hours(hour) - Duration::days(day);
                e.received_at = e.timestamp;
                evs.push(e);
            }
        }
    }
    let fields = serde_json::json!({"measure": "active_users", "window_minutes": 1_440,
        "condition": "above", "value": 5});
    for mode in [true, false] {
        let (h, p) = shop(&evs, mode).await;
        set(&h, &p, "users", fields.clone()).await.unwrap();
        for (hour, ids) in [(0, 5), (3, 5), (12, 10), (23, 5)] {
            let now = midnight + Duration::hours(hour);
            tick(&h, &p, now).await;
            let check = view(&h, &p, "users").await.check.unwrap();
            let people = if mode { 5 } else { ids };
            assert_eq!(check.value, Some(f64::from(people)), "{hour}: {check:?}");
        }
        let rule = serde_json::from_value(fields.clone()).unwrap();
        let noon = midnight + Duration::hours(12);
        let r = replay(&h, &p, &rule, chrono_tz::UTC, noon).await;
        assert!(r.read && r.checked > 5, "{r:?}");
        assert_eq!(r.times == 0, mode, "{r:?}");
    }
}

/// The people the app could not reach are taken off the number they are in:
/// those of the day, or the average of the days. Yesterday the server
/// received the requests that failed, today it did not.
#[tokio::test]
async fn people_out_of_reach_are_taken_off_the_people_of_their_day() {
    let midnight = Utc::now().date_naive().and_time(chrono::NaiveTime::MIN);
    let midnight = midnight.and_utc() - Duration::days(1);
    let mut evs = Vec::new();
    for (day, hour, server) in [(0, -6, Server::Received), (1, 6, Server::NotReceived)] {
        for mut e in events(midnight + Duration::hours(hour), server) {
            e.uuid = format!("{}-{day}", e.uuid);
            if let Some(n) = e.distinct_id.strip_prefix('u') {
                e.distinct_id = id(USER, day * 1_000 + n.parse::<i64>().unwrap());
            }
            evs.push(e);
        }
    }
    let (h, p) = shop(&evs, true).await;
    let all = USERS as f64;
    for (days, left) in [(1, all), (2, all / 2.0)] {
        let fields = serde_json::json!({"measure": "failed_requests",
            "window_minutes": days * 1_440, "condition": "above", "value": 1});
        set(&h, &p, "failed", fields).await.unwrap();
        tick(&h, &p, midnight + Duration::hours(7)).await;
        let check = view(&h, &p, "failed").await.check.unwrap();
        assert_eq!(check.value, Some(left), "{days} days: {check:?}");
    }
}

/// A project that never received the mark says nothing of it, and counts
/// each person once.
#[tokio::test]
async fn a_project_without_anonymous_users_counts_each_person_once() {
    let mut evs = ten_days();
    evs.retain(|e| !e.distinct_id.starts_with(USER));
    let (_dir, q) = store(&evs);
    let b = board(&q, "p", &Filters::default(), None).await.unwrap();
    assert_eq!((b.users.wau, b.users.mau, b.users.known), (1, 1, 1));
    assert_eq!(b.users.anonymous, 40, "10 days of 4 visitors");
    assert_eq!(b.population, None);
    assert_eq!(population::of(&q, "p", "production").await, None);
}

/// Ten days of an app without anybody in detail: 8 visitors a day, and today
/// 5 of the 8 people who came are its first anonymous users. Two visitors
/// meet the same error each day.
fn users_since_today() -> Vec<Event> {
    let (users, visitors) = (
        Kind {
            came: 5,
            used: 5,
            done: 3,
        },
        |came| Kind {
            came,
            used: 0,
            done: 0,
        },
    );
    let mut evs = Vec::new();
    for day in 0..10 {
        let browsers = day * 1_000;
        let mut today = if day == 0 {
            // The first of the users starts the day logged out.
            let mut both = in_browsers(USER, users, 3);
            both.extend(in_browsers(VISITOR, visitors(4), 0));
            both
        } else {
            in_browsers(VISITOR, visitors(8), browsers)
        };
        for n in 0..2 {
            let who = id(VISITOR, browsers + n);
            let page = today.iter().find(|e| e.distinct_id == who).unwrap();
            let mut error = page.clone();
            error.uuid = format!("{}-error", error.uuid);
            error.event = "$error".into();
            error.timestamp += Duration::seconds(1);
            today.push(error);
        }
        within_a_second(&mut today, day);
        for e in &mut today {
            e.uuid = format!("{}-{day}", e.uuid);
            e.session_id = e.session_id.as_ref().map(|s| format!("{s}-{day}"));
        }
        evs.extend(today);
    }
    in_an_experiment(&mut evs);
    evs
}

/// Visitors came for days before the first user did: a number of everybody is
/// the average of all these days, not their sum on the first day of the mode.
#[tokio::test]
async fn visitors_from_before_the_first_user_are_an_average_too() {
    let evs = users_since_today();
    let (dir, _) = store(&evs);
    let (rolled, _) = rolled_copy(dir.path()).await;
    let marked: Vec<Event> = (evs.iter())
        .filter(|e| e.distinct_id.starts_with(USER))
        .cloned()
        .collect();
    for (from, dir) in [("events", dir), ("daily tables", rolled)] {
        let host = host_on(dir, &marked).await;
        let s = surfaces(&host).await;
        s.are(5, 5, 3, 8);
        assert_eq!(s.known, 0, "{from}");
        let src = openlens_engine::source(None);
        let errors = openlens_engine::error_groups(&host.query, "p", &src, &Filters::default())
            .await
            .unwrap();
        let hit: Vec<_> = errors.iter().map(|e| (e.count, e.users)).collect();
        assert_eq!(hit, [(20, 2)], "{from}");
    }
}

/// Ten days with 26 users and 78 visitors, each counted once a day: 2.6 and
/// 7.8 on an average day.
fn uneven_visitors() -> Vec<Event> {
    let came = |came| Kind {
        came,
        used: 0,
        done: 0,
    };
    let mut evs = Vec::new();
    for day in 0..10 {
        let browsers = day * 1_000;
        let users = if day < 4 { 2 } else { 3 };
        let visitors = if day < 2 { 7 } else { 8 };
        let mut today = in_browsers(USER, came(users), browsers + 500);
        today.extend(in_browsers(VISITOR, came(visitors), browsers));
        within_a_second(&mut today, day);
        for e in &mut today {
            e.uuid = format!("{}-{day}", e.uuid);
            e.session_id = e.session_id.as_ref().map(|s| format!("{s}-{day}"));
        }
        evs.extend(today);
    }
    evs
}

/// The visitor stage of the lifecycle is the average of the days too, as the
/// note beside it says, and not the 78 of all the days (#1277, D-341).
#[tokio::test]
async fn the_visitors_of_the_lifecycle_are_those_of_an_average_day() {
    use openlens_engine::lifecycle::{By, lifecycle};
    let evs = uneven_visitors();
    let (dir, _) = store(&evs);
    let (rolled, _) = rolled_copy(dir.path()).await;
    for (from, dir) in [("events", dir), ("daily tables", rolled)] {
        let host = host_on(dir, &evs).await;
        let (m, f) = (map(), Filters::default());
        for by in [By::None, By::Release] {
            let l = lifecycle(&host.query, "p", Some((&m, 1)), &f, by)
                .await
                .unwrap();
            let visitors = &l.total.stages[0];
            assert_eq!((visitors.key, visitors.people), ("visitor", 8), "{from}");
            let rate = l.total.visitor_rate.unwrap();
            assert_eq!((rate.available, rate.visitors), (false, 8), "{from}");
        }
        // The board says the same: 7.8 visitors, and not the 10.4 people of
        // an average day less 2.6 users, each rounded first.
        let b = board(&host.query, "p", &f, Some((&m, 1))).await.unwrap();
        assert_eq!((b.users.mau, b.users.anonymous), (3, 8), "{from}");
        let all = openlens_engine::commands::portfolio::Outcomes::of(&b).visitors;
        assert_eq!(all, 10, "everybody, rounded once too: {from}");
    }
}

/// Somebody who came logged out on several days before they made an account
/// counts on each of them, as in the Visitors block: 10, 10 and 4 days are
/// 2.4 visitors on an average day, and not 3 people over ten days (D-341).
#[tokio::test]
async fn a_visitor_who_made_an_account_counts_on_each_day_they_came() {
    use openlens_engine::lifecycle::{By, lifecycle};
    let one = Kind {
        came: 1,
        used: 0,
        done: 0,
    };
    let mut evs = Vec::new();
    for day in 0..10 {
        let mut today = in_browsers(USER, one, day * 1_000);
        for (n, days) in [10, 10, 4].into_iter().enumerate() {
            let (anon, s) = (format!("web-{n}"), format!("s-web-{n}"));
            if day < days {
                today.push(ev(&anon, "$pageview", &s, 5, "/", "{}"));
            }
            if day == 0 {
                let link = format!(r#"{{"$anon_distinct_id":"{anon}"}}"#);
                today.push(ev(&format!("person-{n}"), "$identify", &s, 4, "/", &link));
            }
        }
        within_a_second(&mut today, day);
        for e in &mut today {
            e.uuid = format!("{}-{day}", e.uuid);
            e.session_id = e.session_id.as_ref().map(|s| format!("{s}-{day}"));
        }
        evs.extend(today);
    }
    let (dir, _) = store(&evs);
    let (rolled, _) = rolled_copy(dir.path()).await;
    for (from, dir) in [("events", dir), ("daily tables", rolled)] {
        let host = host_on(dir, &evs).await;
        let (m, f) = (map(), Filters::default());
        let l = lifecycle(&host.query, "p", Some((&m, 1)), &f, By::None)
            .await
            .unwrap();
        let stages: Vec<_> = l.total.stages.iter().map(|s| (s.key, s.people)).collect();
        assert_eq!(stages[..2], [("visitor", 2), ("account", 3)], "{from}");
        // The rate is still made from people, each one once.
        let rate = l.total.visitor_rate.unwrap();
        assert_eq!((rate.visitors, rate.linked_accounts), (0, 3), "{from}");
    }
}

/// The users of a past week are divided by its days since the first user,
/// not by the Monday after it too.
#[tokio::test]
async fn a_past_week_ends_with_its_sunday() {
    let today = Utc::now().date_naive();
    let monday = today - Duration::days(i64::from(today.weekday().num_days_from_monday()) + 7);
    let five = Kind {
        came: 5,
        used: 0,
        done: 0,
    };
    let mut evs = Vec::new();
    // From its Wednesday to its Sunday.
    for day in 2..7 {
        let noon = (monday + Duration::days(day)).and_hms_opt(12, 0, 0);
        for mut e in in_browsers(USER, five, day * 1_000) {
            e.uuid = format!("{}-{day}", e.uuid);
            e.session_id = e.session_id.map(|s| format!("{s}-{day}"));
            e.timestamp = noon.unwrap().and_utc();
            e.received_at = e.timestamp;
            evs.push(e);
        }
    }
    let host = host(&evs).await;
    let weeks = openlens_engine::goals::weekly(&host.query, "p", None, &Filters::default())
        .await
        .unwrap();
    let mau = weeks.mau.iter().find(|(wk, _)| *wk == monday.to_string());
    assert_eq!(mau.map(|(_, n)| *n), Some(5.0), "{:?}", weeks.mau);
}
