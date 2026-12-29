//! Planned maintenance (#563, D-076): an outage inside a window sends no
//! alert and does not count against availability; the same outage
//! lasting past the window's end is announced at the end.

use std::sync::Mutex;

use openlens_engine::commands::alerts::{self, Seen, track_at};
use openlens_engine::commands::maintenance::{self, ScheduleInput, WindowInput};
use openlens_engine::commands::{Caller, Change, Command, Host, tickets};
use openlens_engine::{Board, EngineError, Filters};
use openlens_featuremap::FeatureMap;
use openlens_meta::maintenance::NewWindow;
use openlens_meta::{Meta, Project};
use openlens_query::{Limits, QueryEngine};

/// A host that keeps the alerts it is asked to send.
pub(crate) struct TestHost {
    dir: tempfile::TempDir,
    meta: Meta,
    query: QueryEngine,
    sent: Mutex<Vec<(String, String)>>,
    /// How each message goes; empty: no channel is there to take one.
    delivery: Mutex<Vec<alerts::Delivery>>,
    map: Mutex<Option<FeatureMap>>,
}

impl TestHost {
    pub(crate) fn new() -> (Self, Project) {
        let dir = tempfile::tempdir().unwrap();
        let meta = Meta::in_memory().unwrap();
        let p = meta.create_project("shop", None).unwrap();
        let query = QueryEngine::new(dir.path(), Limits::default());
        let host = Self {
            dir,
            meta,
            query,
            sent: Mutex::default(),
            delivery: Mutex::default(),
            map: Mutex::default(),
        };
        (host, p)
    }

    /// The project's feature map from now on.
    pub(crate) fn set_map(&self, map: FeatureMap) {
        *self.map.lock().unwrap() = Some(map);
    }

    /// The project's feature map can no longer be read.
    pub(crate) fn lose_map(&self) {
        *self.map.lock().unwrap() = None;
        self.meta.lose_table_for_tests("feature_maps").unwrap();
    }

    /// A query returns at most `rows` rows from now on.
    pub(crate) fn limit_rows(&mut self, rows: usize) {
        let limits = Limits {
            max_rows: rows,
            ..Limits::default()
        };
        self.query = QueryEngine::new(self.dir.path(), limits);
    }

    /// The queries that contain one of `sql` fail from now on.
    pub(crate) fn fail_queries(&mut self, sql: &[&str]) {
        self.query = self.query.failing_for_tests(sql);
    }

    /// Roll up every closed day of `project`, as the server does.
    pub(crate) async fn roll_up(&self, project: &str, features: &openlens_query::DayFeatures) {
        use openlens_storage::rollup;
        let root = self.dir.path();
        for day in rollup::missing(root, project, chrono::Utc::now()).unwrap() {
            let tables = self
                .query
                .rollup_day(project, &day.to_string(), None, features)
                .await
                .unwrap();
            assert!(
                rollup::write(root, project, day, rollup::erasures(root, project), &tables)
                    .unwrap()
            );
        }
    }

    /// Who is identified comes from `source` from now on.
    pub(crate) fn set_identity(&mut self, source: openlens_query::IdentitySource) {
        self.query = self.query.clone().with_identity(source);
    }

    /// What the queries read is noted in `reads` from now on.
    pub(crate) fn note_reads(&mut self, reads: &openlens_query::Reads) {
        self.query = self.query.noting(reads);
    }

    pub(crate) fn sent(&self) -> Vec<(String, String)> {
        self.sent.lock().unwrap().clone()
    }
}

impl Host for TestHost {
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
        self.map.lock().unwrap().clone().map(|m| (m, 1))
    }
    async fn board(
        &self,
        _: &str,
        _: &Filters,
        _: Option<(&FeatureMap, i64)>,
    ) -> openlens_engine::Result<Board> {
        Err(EngineError::InvalidFilter("no board in this test"))
    }
    fn changes(&self, _: &str, _: &[(String, String)], _: i64) -> Vec<Change> {
        Vec::new()
    }
    fn alert_level(&self, _: &str, _: &str) -> String {
        "notify".into()
    }
    async fn send_alert(
        &self,
        msg: &openlens_engine::commands::alert_channels::Message,
    ) -> Vec<alerts::Delivery> {
        self.sent
            .lock()
            .unwrap()
            .push((msg.title.clone(), msg.body.clone()));
        self.delivery.lock().unwrap().clone()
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

fn down(failing: bool) -> Seen<'static> {
    Seen {
        rule: "down",
        failing,
        cause: "https://shop.example: HTTP 503",
        wait: 120,
    }
}

async fn schedule(h: &TestHost, p: &Project, minutes: u32) -> maintenance::MaintenanceWindow {
    let input = ScheduleInput {
        project: p.id.clone(),
        minutes: Some(minutes),
        text: "Database migration".into(),
        ..ScheduleInput::default()
    };
    maintenance::Schedule::run(h, &Caller::default(), input)
        .await
        .unwrap()
}

#[tokio::test]
async fn an_outage_inside_a_window_is_not_announced() {
    let (h, p) = TestHost::new();
    let w = schedule(&h, &p, 30).await;
    assert_eq!(w.state, "running");
    let st = alerts::GetStatus::run(
        &h,
        &Caller::default(),
        alerts::ProjectInput {
            project: p.id.clone(),
        },
    )
    .await
    .unwrap();
    assert_eq!(
        st.state, "maintenance",
        "the component shows under maintenance"
    );
    // Down for most of the window, back before it ends.
    for t in [w.start + 60, w.start + 600, w.start + 1200] {
        track_at(&h, &p.id, &p.name, &down(true), t).await;
    }
    assert!(
        h.meta.open_incident(&p.id, "down").unwrap().is_some(),
        "the incident still opens"
    );
    track_at(&h, &p.id, &p.name, &down(false), w.end - 60).await;
    assert!(
        h.sent().is_empty(),
        "no alert, no reminder, no all-clear: {:?}",
        h.sent()
    );
    // Without the window, the same outage is announced.
    let (h2, p2) = TestHost::new();
    for t in [w.start + 60, w.start + 600] {
        track_at(&h2, &p2.id, &p2.name, &down(true), t).await;
    }
    assert!(!h2.sent().is_empty());
}

#[tokio::test]
async fn an_outage_lasting_past_the_window_is_announced_at_its_end() {
    let (h, p) = TestHost::new();
    let w = schedule(&h, &p, 30).await;
    for t in [w.start + 60, w.start + 600, w.end - 60] {
        track_at(&h, &p.id, &p.name, &down(true), t).await;
    }
    assert!(h.sent().is_empty());
    track_at(&h, &p.id, &p.name, &down(true), w.end).await;
    let sent = h.sent();
    assert_eq!(sent.len(), 1, "announced once, when the window ends");
    assert!(sent[0].1.contains("planned maintenance"), "{:?}", sent[0]);
    // Then the usual: the all-clear when it is back.
    track_at(&h, &p.id, &p.name, &down(false), w.end + 120).await;
    assert!(h.sent().len() > sent.len());
}

#[tokio::test]
async fn ending_a_window_early_announces_from_then() {
    let (h, p) = TestHost::new();
    let w = schedule(&h, &p, 60).await;
    let now = chrono::Utc::now().timestamp();
    track_at(&h, &p.id, &p.name, &down(true), now - 300).await;
    let input = WindowInput {
        project: p.id.clone(),
        id: w.id,
    };
    let ended = maintenance::EndNow::run(&h, &Caller::default(), input)
        .await
        .unwrap();
    assert!(ended.end < w.end);
    track_at(&h, &p.id, &p.name, &down(true), ended.end + 60).await;
    assert_eq!(h.sent().len(), 1);
    // A window that ran cannot be cancelled.
    let again = WindowInput {
        project: p.id.clone(),
        id: w.id,
    };
    assert!(
        maintenance::Cancel::run(&h, &Caller::default(), again)
            .await
            .is_err()
    );
}

/// The certificate check run at `now`, for one that expires at `expires`.
async fn certificate(h: &TestHost, p: &Project, expires: i64, now: i64) {
    for (rule, failing, cause) in alerts::cert_checks(None, "https://shop.example", expires) {
        let seen = Seen {
            rule: &rule,
            failing,
            cause: &cause,
            wait: 0,
        };
        track_at(h, &p.id, &p.name, &seen, now).await;
    }
}

#[tokio::test]
async fn a_certificate_that_runs_out_is_not_announced_as_back() {
    let (h, p) = TestHost::new();
    let now = chrono::Utc::now().timestamp();
    let said = |words: &str| h.sent().iter().filter(|m| m.0.contains(words)).count();
    for hour in 0..2 {
        certificate(&h, &p, now + 5 * 86_400, now + hour * 3600).await;
    }
    assert_eq!(said("about to expire"), 1, "{:?}", h.sent());
    for hour in 2..4 {
        certificate(&h, &p, now - 3 * 3600, now + hour * 3600).await;
    }
    assert_eq!(said("expired certificate"), 1, "{:?}", h.sent());
    assert_eq!(said("is back"), 0, "{:?}", h.sent());
    certificate(&h, &p, now + 90 * 86_400, now + 4 * 3600).await;
    assert!(said("is back") > 0, "renewed: {:?}", h.sent());
    for rule in ["cert", "cert_expired"] {
        assert!(h.meta.open_incident(&p.id, rule).unwrap().is_none());
    }
}

/// The Uptime page's figures.
async fn uptime(h: &TestHost, project: &str) -> alerts::Uptime {
    let input = alerts::ProjectInput {
        project: project.to_owned(),
    };
    alerts::GetUptime::run(h, &Caller::default(), input)
        .await
        .unwrap()
}

#[tokio::test]
async fn availability_leaves_maintenance_out_and_says_how_much() {
    let (h, p) = TestHost::new();
    let now = chrono::Utc::now().timestamp();
    // A day of checks a minute apart; down for half an hour, an hour
    // ago, inside a window.
    let start = now - 86_400;
    let (s, e) = (now - 5400, now - 3600);
    let mut at = start;
    while at <= now {
        let ok = !(s..e).contains(&at);
        h.meta
            .record_check(
                &p.id,
                at,
                ok,
                Some(if ok { 200 } else { 503 }),
                Some(40),
                None,
            )
            .unwrap();
        at += 60;
    }
    let id = h.meta.start_incident(&p.id, "down", s, "HTTP 503").unwrap();
    h.meta.end_incident(id, e).unwrap();
    let without = uptime(&h, &p.id).await.avail.0.unwrap();
    let comps = vec!["production".to_owned()];
    h.meta
        .add_maintenance(
            &p.id,
            &NewWindow {
                starts_at: s - 30,
                ends_at: e,
                components: &comps,
                text: "Database migration",
                created_by: "test",
                now,
            },
        )
        .unwrap();
    let u = uptime(&h, &p.id).await;
    let day = u.avail.0.unwrap();
    assert!(day > without, "the down time in the window is not counted");
    assert!(day >= 1.0, "no down time outside the window");
    assert!(u.maintenance_left_out.0 > 0 && u.maintenance_left_out.1 >= u.maintenance_left_out.0);
    assert_eq!(u.maintenance.len(), 1);
    assert_eq!(u.maintenance[0].state, "ended");
}

/// A window is announced once somebody was told, or will be.
#[tokio::test]
async fn a_window_nobody_heard_of_is_not_announced() {
    let (h, p) = TestHost::new();
    let went = |error: Option<&str>, retrying| alerts::Delivery {
        channel: "webhook".into(),
        error: error.map(str::to_owned),
        target: None,
        status: None,
        retrying,
    };
    let (taken, refused) = (went(None, false), went(Some("HTTP 404"), false));
    let retried = went(Some("HTTP 503"), true);
    for (delivery, announced) in [
        (vec![], false),
        (vec![refused.clone()], false),
        (vec![refused.clone(), retried], true),
        (vec![refused, taken], true),
    ] {
        *h.delivery.lock().unwrap() = delivery;
        check_announced(&h, &p, announced).await;
    }
    // Quiet hours hold the message: it goes out when they end.
    h.delivery.lock().unwrap().clear();
    let hour = chrono::Utc::now().timestamp() / 3600 % 24;
    let quiet = format!("{{\"quiet\":[{hour},{}]}}", (hour + 2) % 24);
    h.meta.set_project_setting(&p.id, "alerts", &quiet).unwrap();
    check_announced(&h, &p, true).await;
}

async fn check_announced(h: &TestHost, p: &Project, announced: bool) {
    let input = ScheduleInput {
        project: p.id.clone(),
        minutes: Some(30),
        text: "Database migration".into(),
        announce: true,
        ..ScheduleInput::default()
    };
    let before = h.sent().len();
    let w = maintenance::Schedule::run(h, &Caller::default(), input)
        .await
        .unwrap();
    assert_eq!(h.sent().len(), before + 1, "sent once");
    assert_eq!(w.announced, announced);
    let stored = h.meta.maintenance_window(&p.id, w.id).unwrap().unwrap();
    assert_eq!(stored.announced_at.is_some(), announced);
}
