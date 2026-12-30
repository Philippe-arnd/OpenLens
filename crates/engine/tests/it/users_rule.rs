//! Who counts as a user, on every surface (#1170, D-150, D-191): an
//! identified person; every visitor while nobody outside the team was
//! identified; never the team nor `$server`.

use openlens_engine::commands::features::{Health, HealthInput};
use openlens_engine::commands::releases::{ReleaseReport, ReportInput};
use openlens_engine::commands::{Caller, Change, Command, Host, alert_channels, alerts, tickets};
use openlens_engine::releases::State;
use openlens_engine::{Board, Filters, History, board, goals};
use openlens_event::Event;
use openlens_featuremap::{FeatureMap, parse};
use openlens_meta::{Meta, Project};
use openlens_query::{Limits, QueryEngine};
use openlens_storage::{FlushPolicy, Writer};

use super::churn_rollup::rolled_copy;
use super::lifecycle::{ev, store};

/// The feature every kind of person uses, and one nobody uses.
pub(super) fn map() -> FeatureMap {
    parse(
        "roles:\n  - key: member\n    match: [member]\n\
         features:\n  - key: search\n    name: Search\n    entry: { routes: ['/search'] }\n    success: search_done\n\
         \x20 - key: export\n    name: Export\n    entry: { routes: ['/export'] }\n",
    )
    .map
    .unwrap()
}

/// How many people of a kind came, used *search* and reached its success.
#[derive(Clone, Copy)]
pub(super) struct Kind {
    pub(super) came: usize,
    pub(super) used: usize,
    pub(super) done: usize,
}

/// The events of `n` people named `name-0`, `name-1`…, one session each.
pub(super) fn people(name: &str, n: Kind, identify: Option<&str>) -> Vec<Event> {
    let mut evs = Vec::new();
    for i in 0..n.came {
        let (who, s) = (format!("{name}-{i}"), format!("s-{name}-{i}"));
        evs.push(ev(&who, "$pageview", &s, 90, "/", "{}"));
        if let Some(props) = identify {
            evs.push(ev(&who, "$identify", &s, 89, "/", props));
        }
        if i < n.used {
            evs.push(ev(&who, "$click", &s, 80, "/search", "{}"));
        }
        if i < n.done {
            evs.push(ev(&who, "search_done", &s, 79, "/search", "{}"));
        }
    }
    for e in &mut evs {
        e.role = Some("member".into());
    }
    evs
}

/// Everyone who can be mistaken for a user (#1170): identified users, the
/// last of whom started logged out (a linked anonymous id), anonymous
/// visitors, two people of the team, and the `$server` pseudo user.
pub(super) fn mixed(users: Kind, visitors: Kind) -> Vec<Event> {
    let mut evs = people("user", users, Some("{}"));
    let last = format!("user-{}", users.came - 1);
    let s = format!("s-{last}");
    evs.push(ev("linked", "$pageview", &s, 95, "/", "{}"));
    let link = r#"{"$anon_distinct_id":"linked"}"#;
    evs.push(ev(&last, "$identify", &s, 88, "/", link));
    evs.extend(people("anon", visitors, None));
    let team = Kind {
        came: 2,
        used: 2,
        done: 2,
    };
    evs.extend(people("team", team, Some(r#"{"$internal":true}"#)));
    for (event, path) in [("$error", "/search"), ("search_done", "/search")] {
        let mut e = ev("$server", event, "s-server", 70, path, "{}");
        e.role = Some("member".into());
        evs.push(e);
    }
    evs
}

/// What `openlens-cli verify` sends to check the linkage (#711): a visit
/// and an `$identify` of a test person of the team, in `development`.
fn verify_run() -> Vec<Event> {
    let mut page = ev("verify-anon", "$pageview", "s-verify", 6, "/", "{}");
    let mut who = ev(
        "verify-person",
        "$identify",
        "s-verify",
        5,
        "/",
        r#"{"$anon_distinct_id":"verify-anon","$internal":true}"#,
    );
    page.environment = "development".into();
    who.environment = "development".into();
    vec![page, who]
}

/// #1163: an app without login keeps its visitors as users after
/// `openlens-cli verify` (or any team member) was identified; the first
/// identified person outside the team ends that.
#[tokio::test]
async fn a_team_member_does_not_end_the_count_of_visitors_as_users() {
    let mut evs: Vec<Event> = (0..5)
        .map(|i| {
            ev(
                &format!("anon-{i}"),
                "$pageview",
                &format!("s-{i}"),
                30,
                "/",
                "{}",
            )
        })
        .collect();
    let users = |evs: Vec<Event>| async move {
        let (_dir, q) = store(&evs);
        let b = board(&q, "p", &Filters::default(), None).await.unwrap();
        (b.users.mau, b.users.known, b.users.anonymous)
    };
    let before = users(evs.clone()).await;
    assert_eq!(before, (5, 5, 0), "nobody identified: visitors are users");
    evs.extend(verify_run());
    assert_eq!(users(evs.clone()).await, before, "the team ends nothing");
    evs.push(ev("alice", "$identify", "s-alice", 20, "/", "{}"));
    assert_eq!(
        users(evs).await,
        (1, 1, 5),
        "one identified person: only identified people are users"
    );
}

/// #1165: the board divides the feature's users by the active users, as the
/// goal does; visitors are in neither, and their uses still count.
#[tokio::test]
async fn board_adoption_is_the_share_of_users_and_equals_the_goal() {
    let (users, visitors) = (
        Kind {
            came: 10,
            used: 4,
            done: 2,
        },
        Kind {
            came: 16,
            used: 12,
            done: 9,
        },
    );
    let m = map();
    let f = Filters::default();
    let (_dir, q) = store(&mixed(users, visitors));
    let b = board(&q, "p", &f, Some((&m, 1))).await.unwrap();
    let search = b.features.iter().find(|x| x.key == "search").unwrap();
    assert_eq!(b.users.mau, 10);
    assert_eq!((search.users, search.completed_users), (4, 2), "{search:?}");
    // One day each, two when the test runs over midnight.
    assert!(search.user_days <= 2 * search.users, "{search:?}");
    assert!(
        search.uses > 16 && search.completed > 11,
        "actions count on all traffic: {search:?}"
    );
    let member = |list: &[openlens_engine::RoleUsers]| {
        list.iter()
            .find(|r| r.role.as_deref() == Some("member"))
            .map(|r| r.users)
    };
    assert_eq!(member(&b.roles), Some(10));
    assert_eq!(
        b.detail.role_features,
        vec![("member".to_owned(), "search".to_owned(), 4)]
    );
    let matrix = openlens_engine::role_matrix(&q, "p", &m, Some(1), &f)
        .await
        .unwrap();
    assert_eq!(member(&matrix.roles), Some(10));
    assert_eq!(matrix.cells, b.detail.role_features);
    let curve = b
        .curves
        .as_ref()
        .and_then(|c| c.features.iter().find(|x| x.key == "search"))
        .unwrap();
    assert_eq!((curve.now, curve.before), (4, 0), "{curve:?}");
    let weeks = goals::weekly(&q, "p", Some(&m), &f).await.unwrap();
    let goal = weeks.adoption_now.get("search").copied().unwrap();
    let shown = search.users as f64 / b.users.mau as f64;
    assert!((goal - shown).abs() < 1e-9, "goal {goal}, board {shown}");
    // The trend of a goal on its success is made of the same people as the
    // value now: 2 of the 4 users, not 11 of the 16 people.
    let week = weeks.success["search"].last().unwrap().1;
    let now = search.completed_users as f64 / search.users as f64;
    assert!((week - now).abs() < 1e-9, "week {week}, board {now}");
}

/// #1165: while nobody was identified, every visitor is a user of the
/// feature, the server is not.
#[tokio::test]
async fn an_app_without_login_keeps_its_visitors_in_adoption() {
    let visitors = Kind {
        came: 6,
        used: 3,
        done: 1,
    };
    let mut evs = people("anon", visitors, None);
    evs.push(ev(
        "$server",
        "search_done",
        "s-server",
        70,
        "/search",
        "{}",
    ));
    let m = map();
    let (_dir, q) = store(&evs);
    let b = board(&q, "p", &Filters::default(), Some((&m, 1)))
        .await
        .unwrap();
    let search = b.features.iter().find(|x| x.key == "search").unwrap();
    assert_eq!(b.users.mau, 6);
    assert_eq!((search.users, search.completed_users), (3, 1), "{search:?}");
}

/// #1166: users back after a gap are users, on the board and on the Churn
/// page: a visitor who comes back counts only while nobody was identified.
#[tokio::test]
async fn a_visitor_who_comes_back_is_not_a_user_back_after_a_gap() {
    let back = |who: &str| {
        let day = 24 * 60;
        [
            ev(who, "$pageview", &format!("old-{who}"), 40 * day, "/", "{}"),
            ev(who, "$pageview", &format!("new-{who}"), 60, "/", "{}"),
        ]
    };
    let counts = |evs: Vec<Event>| async move {
        let (_dir, q) = store(&evs);
        let f = Filters::default();
        let b = board(&q, "p", &f, None).await.unwrap();
        let c = openlens_engine::churn(&q, "p", None, &f, openlens_engine::churn::Quiet::default())
            .await
            .unwrap();
        (b.detail.resurrected, c.resurrected)
    };
    let mut evs: Vec<Event> = ["anon-1", "anon-2", "anon-3"]
        .into_iter()
        .flat_map(back)
        .collect();
    assert_eq!(counts(evs.clone()).await, (3, 3), "nobody identified");
    evs.extend(back("alice"));
    evs.push(ev("alice", "$identify", "new-alice", 59, "/", "{}"));
    assert_eq!(counts(evs).await, (1, 1), "alice only");
}

/// A host with the events of a test and the map of [`map`].
pub(super) struct Mixed {
    dir: tempfile::TempDir,
    pub(super) query: QueryEngine,
    meta: Meta,
}

impl Mixed {
    fn new(evs: &[Event]) -> Self {
        let (dir, query) = store(evs);
        Self::of(dir, query)
    }

    /// The events in `dir`, read by `query`.
    pub(super) fn of(dir: tempfile::TempDir, query: QueryEngine) -> Self {
        let meta = Meta::in_memory().unwrap();
        assert_eq!(meta.create_project("p", None).unwrap().id, "p");
        Self { dir, query, meta }
    }
}

impl Host for Mixed {
    fn meta(&self) -> &Meta {
        &self.meta
    }
    fn query(&self) -> &QueryEngine {
        &self.query
    }
    async fn project(&self, id: &str) -> Option<Project> {
        self.meta.project(id).ok().flatten()
    }
    async fn feature_map(&self, _: &str) -> Option<(FeatureMap, i64)> {
        Some((map(), 1))
    }
    async fn board(
        &self,
        project: &str,
        f: &Filters,
        m: Option<(&FeatureMap, i64)>,
    ) -> openlens_engine::Result<Board> {
        let long = openlens_engine::Long::of(&self.query, project, f, m.map(|m| m.1)).await;
        openlens_engine::board_reusing(&self.query, project, f, m, None, &long).await
    }
    fn changes(&self, _: &str, _: &[(String, String)], _: i64) -> Vec<Change> {
        Vec::new()
    }
    fn alert_level(&self, _: &str, _: &str) -> String {
        "log".into()
    }
    async fn send_alert(&self, _: &alert_channels::Message) -> Vec<alerts::Delivery> {
        Vec::new()
    }
    fn github(&self, _: &str) -> Option<tickets::GitHub> {
        None
    }
    async fn github_call(
        &self,
        _: &str,
        _: &str,
        _: &str,
        _: Option<serde_json::Value>,
    ) -> Result<serde_json::Value, String> {
        Err("no GitHub in this test".into())
    }
    fn set_github_token(&self, _: &str) -> Result<(), String> {
        Ok(())
    }
    fn random_hex(&self, bytes: usize) -> String {
        "0".repeat(bytes * 2)
    }
    fn data_dir(&self) -> &std::path::Path {
        self.dir.path()
    }
}

/// The health of *search*, as the API and the MCP tool give it.
pub(super) async fn search_health(host: &Mixed) -> openlens_engine::feature_health::FeatureHealth {
    let input = HealthInput {
        project: "p".into(),
        key: "search".into(),
        environment: None,
    };
    Health::run(host, &Caller::default(), input).await.unwrap()
}

/// #1167: feature health, map health, the feature's page, the feature map
/// page and the friction card count users; uses, errors and sessions stay
/// on all traffic.
#[tokio::test]
async fn a_feature_has_the_same_users_on_every_surface() {
    let (users, visitors) = (
        Kind {
            came: 12,
            used: 10,
            done: 2,
        },
        Kind {
            came: 24,
            used: 20,
            done: 20,
        },
    );
    let mut evs = mixed(users, visitors);
    for e in &mut evs {
        e.flags = Some("beta".into());
    }
    let host = Mixed::new(&evs);
    let (q, m, f) = (&host.query, map(), Filters::default());

    let health = search_health(&host).await;
    let used = &health.measures.use_;
    assert_eq!((used.users, used.active), (10, 12), "{used:?}");
    assert_eq!(used.success, Some((2, 0)), "{used:?}");
    let member = &health.roles[0];
    assert_eq!((member.users, member.active), (10, 12), "{member:?}");
    let sessions = i64::try_from(users.used + visitors.used + 1).unwrap();
    let errors = &health.measures.errors;
    assert_eq!((errors.sessions, errors.with_errors), (sessions, 1));

    let ctx = openlens_engine::feature_context(q, "p", &m, &History::default(), &f, "search")
        .await
        .unwrap()
        .unwrap();
    let mapped = ctx.health.as_ref().unwrap();
    assert_eq!((mapped.users, mapped.success_users), (10, 2), "{mapped:?}");
    assert!(mapped.uses > sessions, "uses are everyone's: {mapped:?}");
    assert_eq!(ctx.roles, vec![("member".to_owned(), 10, 2)]);
    let flag = &ctx.flags[0];
    assert_eq!((flag.users, flag.success_users), (10, 2), "{flag:?}");
    assert_eq!(flag.success_rate, Some(0.2));
    let v1 = ctx.releases.iter().find(|r| r.release == "v1").unwrap();
    assert_eq!((v1.users, v1.success_users), (10, 2), "{v1:?}");
    assert_eq!(v1.success_rate, Some(0.2));
    assert!(v1.uses > sessions, "{v1:?}");
    assert_eq!(ctx.errors.iter().map(|e| e.count).sum::<i64>(), 1);
    assert_eq!(ctx.sessions.len(), users.used + visitors.used + 1);

    let live = openlens_engine::reads::map_live(q, "p", Some(&m)).await;
    let live = live.uses.iter().find(|(k, _, _)| k == "search").unwrap();
    assert_eq!(live.2, 10, "{live:?}");

    // 2 of the 10 users finish; with the visitors most people would.
    let b = board(q, "p", &f, Some((&m, 1))).await.unwrap();
    let all = b.comparisons();
    let c = all
        .iter()
        .find(|c| c.kind == "finish" && c.subject == "search")
        .unwrap();
    assert_eq!(c.a.n, 10, "{c:?}");
    assert!((c.a.value - 0.2).abs() < 1e-9, "{c:?}");
}

/// A server error sent with a person's session: `$server` is nobody, as on
/// the Errors page, and the session is still that person's.
#[tokio::test]
async fn the_server_is_not_a_person_on_a_feature_s_page() {
    let (_dir, q) = store(&[
        ev("alice", "$identify", "s-1", 10, "/", "{}"),
        ev("alice", "$click", "s-1", 9, "/search", "{}"),
        ev("$server", "$error", "s-1", 8, "/search", "{}"),
    ]);
    let (m, f) = (map(), Filters::default());
    let ctx = openlens_engine::feature_context(&q, "p", &m, &History::default(), &f, "search")
        .await
        .unwrap()
        .unwrap();
    assert_eq!((ctx.errors[0].count, ctx.errors[0].users), (1, 0));
    assert_eq!(ctx.sessions[0].distinct_id, "alice");
}

/// #1167: without anyone identified the visitors are the users, never
/// `$server`; once someone is, a feature only visitors use is not unused.
#[tokio::test]
async fn feature_health_without_login_counts_visitors_but_not_the_server() {
    let visitors = Kind {
        came: 6,
        used: 5,
        done: 4,
    };
    let mut evs = people("anon", visitors, None);
    evs.push(ev(
        "$server",
        "search_done",
        "s-server",
        70,
        "/search",
        "{}",
    ));
    let used = search_health(&Mixed::new(&evs)).await.measures.use_;
    assert_eq!((used.users, used.active), (5, 6), "{used:?}");
    assert_eq!(used.success, Some((4, 0)), "{used:?}");

    let nobody = Kind {
        came: 4,
        used: 0,
        done: 0,
    };
    evs.extend(people("user", nobody, Some("{}")));
    let host = Mixed::new(&evs);
    let health = search_health(&host).await;
    assert!(
        health.summary.starts_with("Only visitors"),
        "{}",
        health.summary
    );
    let h = openlens_engine::map_health(&host.query, "p", &map(), &Filters::default())
        .await
        .unwrap();
    let search = h.features.iter().find(|x| x.key == "search").unwrap();
    assert_eq!((search.users, search.status), (0, "low_sample"));
    assert!(
        !h.findings
            .iter()
            .any(|x| x.feature.as_deref() == Some("search") && x.kind.starts_with("success")),
        "{:?}",
        h.findings
    );
}

/// Everything within the last 5 minutes, in the same order.
fn recent(evs: &mut [Event]) {
    let now = chrono::Utc::now();
    for e in evs {
        e.timestamp = now - (now - e.timestamp) / 60;
        e.received_at = e.timestamp;
    }
}

/// #1168: Audience and Pages count all visitors, Breakdown and Live show
/// users beside them; the team and `$server` are in none.
#[tokio::test]
async fn users_and_all_visitors_are_counted_side_by_side() {
    let (users, visitors) = (
        Kind {
            came: 5,
            used: 3,
            done: 1,
        },
        Kind {
            came: 9,
            used: 6,
            done: 2,
        },
    );
    let mut evs = mixed(users, visitors);
    recent(&mut evs);
    let (_dir, q) = store(&evs);
    let (m, f) = (map(), Filters::default());
    let a = openlens_engine::audience(&q, "p", Some(&m), &f)
        .await
        .unwrap();
    assert_eq!((a.users, a.all_visitors), (5, 14));

    let src = openlens_engine::source(Some(&m));
    let pages = openlens_engine::pages(&q, "p", &src, &f, None)
        .await
        .unwrap();
    let home = pages.iter().find(|p| p.path == "/").unwrap();
    assert_eq!(home.all_visitors, 14);

    let rows = openlens_engine::breakdown(&q, "p", Some(&m), &f, "role")
        .await
        .unwrap();
    let member = rows
        .iter()
        .find(|r| r.value.as_deref() == Some("member"))
        .unwrap();
    assert_eq!((member.users, member.all_visitors), (5, 14), "{member:?}");
    assert_eq!(member.errors, 1, "errors stay on all traffic");

    let l = openlens_engine::live(&q, "p", Some(&m), &f).await.unwrap();
    assert_eq!((l.users_5m, l.all_visitors_5m), (5, 14));
    assert_eq!((l.users_30m, l.all_visitors_30m), (5, 14));
    assert_eq!(l.roles, vec![("member".to_owned(), 5, 14)]);
    assert_eq!(l.features, vec![("search".to_owned(), 3, 9)]);
}

/// #1168: only the server sends events: nobody is on the app.
#[tokio::test]
async fn the_server_alone_is_nobody() {
    let (_dir, q) = store(&[ev("$server", "$error", "s-server", 1, "/", "{}")]);
    let l = openlens_engine::live(&q, "p", None, &Filters::default())
        .await
        .unwrap();
    assert_eq!((l.users_30m, l.all_visitors_30m, l.errors_30m), (0, 0, 1));
}

/// Everyone at the same instant, so that no test day splits them.
fn at_once(evs: &mut [Event]) {
    let at = chrono::Utc::now() - chrono::Duration::minutes(2);
    for e in evs {
        e.timestamp = at;
        e.received_at = at;
    }
}

/// #1169: one release has one number of users, on Releases, on the board's
/// table and in its verdict; all visitors is beside it.
#[tokio::test]
async fn a_release_has_the_users_of_its_verdict() {
    let (users, visitors) = (
        Kind {
            came: 5,
            used: 3,
            done: 1,
        },
        Kind {
            came: 9,
            used: 6,
            done: 2,
        },
    );
    let mut evs = mixed(users, visitors);
    at_once(&mut evs);
    let host = Mixed::new(&evs);
    let f = Filters::default();
    let r = openlens_engine::releases::releases(&host.query, "p", "UTC", None, &[], &[])
        .await
        .unwrap();
    let v1 = r.releases.iter().find(|x| x.release == "v1").unwrap();
    assert_eq!((v1.users, v1.all_visitors), (5, 14), "{v1:?}");
    let b = board(&host.query, "p", &f, None).await.unwrap();
    let on_board = &b.detail.releases[0];
    assert_eq!((on_board.users, on_board.all_visitors), (5, 14));
    let bar = openlens_engine::filter_options(&host.query, "p", &f, None)
        .await
        .unwrap();
    // The filter bar names it, without a number.
    assert_eq!(bar.newest_releases[0].release, "v1");
    let input = ReportInput {
        project: "p".into(),
        release: "v1".into(),
        ..ReportInput::default()
    };
    let report = ReleaseReport::run(&host, &Caller::default(), input)
        .await
        .unwrap();
    assert_eq!(report.current.users, v1.users);
}

/// #1169: a release only the team tries takes no share from the one the
/// visitors run, on Releases and Delivery; staging, where only the team
/// goes, still has a live release.
#[tokio::test]
async fn the_team_takes_no_rollout_share_unless_it_is_alone() {
    let crowd = |n: usize| Kind {
        came: n,
        used: 0,
        done: 0,
    };
    let mut evs = people("anon", crowd(3), None);
    let mut team = people("team", crowd(30), Some(r#"{"$internal":true}"#));
    for e in &mut team {
        e.release = Some("v2".into());
    }
    let mut staging = people("tester", crowd(2), Some(r#"{"$internal":true}"#));
    for e in &mut staging {
        e.environment = "staging".into();
    }
    evs.extend(team);
    evs.extend(staging);
    at_once(&mut evs);
    let (_dir, q) = store(&evs);
    let r = openlens_engine::releases::releases(&q, "p", "UTC", None, &[], &[])
        .await
        .unwrap();
    let of = |env: &str, name: &str| {
        let x = r
            .releases
            .iter()
            .find(|x| x.environment == env && x.release == name)
            .unwrap();
        (x.state, x.share, x.users, x.all_visitors)
    };
    assert_eq!(of("production", "v1"), (State::Live, 1.0, 3, 3));
    assert_eq!(of("production", "v2"), (State::RollingOut, 0.0, 0, 0));
    assert_eq!(of("staging", "v1"), (State::Live, 1.0, 0, 0));
    let known = Default::default();
    let d = openlens_engine::delivery::delivery(&r, Some("production"), 90, &[], &known);
    assert_eq!(d.environments.len(), 1, "the one asked for: {d:?}");
    assert_eq!(d.environments[0].changes, 1, "v1 reached live: {d:?}");
}

/// The numbers that count people on every surface, by the people they count.
/// A new surface that counts users joins one of the lists.
pub(super) struct Surfaces {
    /// Users of the app.
    pub(super) app: Vec<(&'static str, i64)>,
    /// Users of *search*.
    pub(super) feature: Vec<(&'static str, i64)>,
    /// Users of *search* who reached its success.
    pub(super) success: Vec<(&'static str, i64)>,
    /// All visitors, users included.
    pub(super) everyone: Vec<(&'static str, i64)>,
    /// The users of the board known from one day to the next.
    pub(super) known: i64,
}

impl Surfaces {
    /// Every surface gives these numbers.
    pub(super) fn are(&self, app: i64, feature: i64, success: i64, everyone: i64) {
        for (what, list, expected) in [
            ("users of the app", &self.app, app),
            ("users of the feature", &self.feature, feature),
            ("users who succeeded", &self.success, success),
            ("all visitors", &self.everyone, everyone),
        ] {
            for (surface, n) in list {
                assert_eq!(*n, expected, "{what}: {surface}");
            }
        }
    }
}

/// Every event with the flag `beta` and in the arm `a` of `exp`, for the
/// surfaces that read them.
pub(super) fn in_an_experiment(evs: &mut [Event]) {
    for e in evs {
        e.flags = Some("beta".into());
        if e.event != "$identify" {
            e.properties = r#"{"$variants":"exp=a"}"#.into();
        }
    }
}

/// Read every surface of `host`.
pub(super) async fn surfaces(host: &Mixed) -> Surfaces {
    let (q, f) = (&host.query, Filters::default());
    let mut m = map();
    m.features[0].steps = vec!["$click".into()];
    let m = &m;
    let b = board(q, "p", &f, Some((m, 1))).await.unwrap();
    let bar = openlens_engine::filter_options(q, "p", &f, Some(m))
        .await
        .unwrap();
    let matrix = openlens_engine::role_matrix(q, "p", m, Some(1), &f)
        .await
        .unwrap();
    let digest = openlens_engine::digest(q, "p", Some((m, 1)), &openlens_engine::Week::default())
        .await
        .unwrap();
    let audience = openlens_engine::audience(q, "p", Some(m), &f)
        .await
        .unwrap();
    let by_role = openlens_engine::breakdown(q, "p", Some(m), &f, "role")
        .await
        .unwrap();
    let by_feature = openlens_engine::breakdown(q, "p", Some(m), &f, "feature")
        .await
        .unwrap();
    let live = openlens_engine::live(q, "p", Some(m), &f).await.unwrap();
    let mapped = openlens_engine::map_health(q, "p", m, &f).await.unwrap();
    let ctx = openlens_engine::feature_context(q, "p", m, &History::default(), &f, "search")
        .await
        .unwrap()
        .unwrap();
    let map_page = openlens_engine::reads::map_live(q, "p", Some(m)).await;
    let releases = openlens_engine::releases::releases(q, "p", "UTC", None, &[], &[])
        .await
        .unwrap();
    let input = ReportInput {
        project: "p".into(),
        release: "v1".into(),
        ..ReportInput::default()
    };
    let verdict = ReleaseReport::run(host, &Caller::default(), input)
        .await
        .unwrap();
    let health = search_health(host).await;
    let member = |list: &[openlens_engine::RoleUsers]| {
        list.iter()
            .find(|r| r.role.as_deref() == Some("member"))
            .map_or(0, |r| r.users)
    };
    let row = |rows: &[openlens_engine::BreakdownRow], value: &str| {
        rows.iter()
            .find(|r| r.value.as_deref() == Some(value))
            .map_or(0, |r| r.users)
    };
    let release = releases.releases.iter().find(|r| r.release == "v1");

    let search = b.features.iter().find(|x| x.key == "search").unwrap();
    let search_map = mapped.features.iter().find(|x| x.key == "search").unwrap();
    let curve = b
        .curves
        .as_ref()
        .and_then(|c| c.features.iter().find(|x| x.key == "search"));
    let journey = b
        .detail
        .journeys
        .iter()
        .find(|j| j.success == "search_done");
    let arms = openlens_engine::variant_readout(q, "p", Some(m), &f, "exp", &[])
        .await
        .unwrap();
    Surfaces {
        app: vec![
            ("board, monthly", b.users.mau),
            ("board, weekly", b.users.wau),
            ("board, role", member(&b.roles)),
            ("board, release", b.detail.releases[0].users),
            ("board, flag", b.aside.flag_cohorts[0].with.users),
            ("filter bar, role", member(&bar.roles)),
            ("who uses what", member(&matrix.roles)),
            ("digest", digest.users.now),
            ("audience", audience.users),
            ("breakdown", row(&by_role, "member")),
            ("live", live.users_30m),
            ("live, role", live.roles[0].1),
            ("releases", release.map_or(0, |r| r.users)),
            ("release verdict", verdict.current.users),
            ("feature health, active", health.measures.use_.active),
            ("feature health, role", health.roles[0].active),
        ],
        feature: vec![
            ("board", search.users),
            ("board, role", b.detail.role_features[0].2),
            ("board, funnel", b.detail.funnels[0].steps[0].users),
            ("who uses what", matrix.cells[0].2),
            ("breakdown", row(&by_feature, "search")),
            ("live", live.features[0].1),
            ("feature health", health.measures.use_.users),
            ("feature health, role", health.roles[0].users),
            ("map health", search_map.users),
            ("feature page, role", ctx.roles[0].1),
            ("feature page, flag", ctx.flags[0].users),
            ("feature page, release", ctx.releases[0].users),
            ("feature map page", map_page.uses[0].2),
            ("board, curve", curve.map_or(0, |x| x.now)),
        ],
        success: vec![
            ("board", search.completed_users),
            ("board, funnel", b.detail.funnels[0].steps[1].users),
            ("board, journey", journey.map_or(0, |j| j.users)),
            (
                "feature health",
                health.measures.use_.success.map_or(0, |s| s.0),
            ),
            ("map health", search_map.success_users),
            ("feature page, role", ctx.roles[0].2),
            ("feature page, flag", ctx.flags[0].success_users),
            ("feature page, release", ctx.releases[0].success_users),
        ],
        everyone: vec![
            ("board", b.users.all_visitors()),
            ("digest", digest.visitors.now),
            ("audience", audience.all_visitors),
            ("live", live.all_visitors_30m),
            ("board, release", b.detail.releases[0].all_visitors),
            ("releases", release.map_or(0, |r| r.all_visitors)),
            ("experiment arm", arms[0].all_visitors),
        ],
        known: b.users.known,
    }
}

/// #1170: every surface that says "users" gives the same number for the
/// same people, and the counts of everyone are side by side: the team and
/// the server are in none.
#[tokio::test]
async fn every_surface_counts_the_same_users() {
    let (users, visitors) = (
        Kind {
            came: 12,
            used: 10,
            done: 4,
        },
        Kind {
            came: 24,
            used: 20,
            done: 11,
        },
    );
    let mut evs = mixed(users, visitors);
    recent(&mut evs);
    in_an_experiment(&mut evs);
    let s = surfaces(&Mixed::new(&evs)).await;
    s.are(12, 10, 4, 36);
    assert_eq!(s.known, 12, "board, known");
}

/// #1170, D-195: journeys are kept an hour, but not across the first
/// identified person, who changes who is a user.
#[tokio::test]
async fn kept_journeys_are_not_those_of_visitors_once_someone_is_identified() {
    let all = Kind {
        came: 5,
        used: 5,
        done: 5,
    };
    let dir = tempfile::tempdir().unwrap();
    let (mut w, _) = Writer::open(dir.path(), FlushPolicy::default()).unwrap();
    let q = QueryEngine::new(dir.path(), Limits::default());
    let (m, f) = (map(), Filters::default());
    w.append(&people("anon", all, None)).unwrap();
    w.flush().unwrap();
    let before = board(&q, "p", &f, Some((&m, 1))).await.unwrap();
    assert_eq!(before.detail.journeys[0].users, 5, "visitors are the users");
    w.append(&[ev("alice", "$identify", "s-alice", 5, "/", "{}")])
        .unwrap();
    w.flush().unwrap();
    // Another engine on the same data: who is identified is read again.
    let q = QueryEngine::new(dir.path(), Limits::default());
    let after = board(&q, "p", &f, Some((&m, 1))).await.unwrap();
    let left = &after.detail.journeys;
    assert!(left.is_empty(), "{left:?}");
}

/// A visitor identified days after a visit counts as that user on the closed
/// days too, whether they are read from their events or from the rollups
/// written before anyone knew who it was.
#[tokio::test]
async fn a_visitor_identified_after_a_day_was_rolled_up_is_a_user_on_it() {
    const DAY: i64 = 24 * 60;
    let (dir, _) = store(&[
        ev("alice", "$identify", "s-alice", 6 * DAY, "/", "{}"),
        ev("alice", "$pageview", "s-alice", 6 * DAY - 1, "/", "{}"),
        ev("anon-bob", "$pageview", "s-bob", 5 * DAY, "/", "{}"),
        ev("anon-bob", "$click", "s-bob", 5 * DAY - 1, "/", "{}"),
        ev("stranger", "$pageview", "s-stranger", 5 * DAY, "/", "{}"),
    ]);
    let (rolled, _) = rolled_copy(dir.path()).await;
    let link = r#"{"$anon_distinct_id":"anon-bob"}"#;
    let mut seen = Vec::new();
    for root in [dir.path(), rolled.path()] {
        let (mut w, _) = Writer::open(root, FlushPolicy::default()).unwrap();
        w.append(&[ev("bob", "$identify", "s-later", 5, "/", link)])
            .unwrap();
        w.flush().unwrap();
        let q = QueryEngine::new(root, Limits::default());
        let b = board(&q, "p", &Filters::default(), None).await.unwrap();
        let r = &b.detail.releases[0];
        seen.push((
            (b.users.mau, b.users.known, b.users.anonymous),
            (r.users, r.all_visitors),
        ));
    }
    assert_eq!(seen[0], ((2, 2, 1), (2, 3)), "from the events");
    assert_eq!(seen[1], seen[0], "from the rollups");
}

/// *Uses (7 d)* on the Features page is the last 7 times 24 hours, as on the
/// board: not what came earlier on the first of these days (#1277).
#[tokio::test]
async fn the_uses_of_the_map_page_are_those_of_seven_whole_days() {
    let week = 7 * 24 * 60;
    let mut evs = Vec::new();
    for (who, mins) in [("late", week + 1), ("early", week - 5), ("now", 5)] {
        let s = format!("s-{who}");
        evs.push(ev(who, "$identify", &s, mins, "/", "{}"));
        evs.push(ev(who, "$click", &s, mins, "/search", "{}"));
        evs.push(ev(who, "search_done", &s, mins, "/search", "{}"));
    }
    let (_dir, q) = super::lifecycle::store(&evs);
    let live = openlens_engine::reads::map_live(&q, "p", Some(&map())).await;
    assert_eq!(live.uses, [("search".to_owned(), 4, 2)]);
    assert_eq!(live.success_hits, [("search_done".to_owned(), 2)]);
}
