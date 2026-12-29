//! Next actions (#715, D-114, D-166): an agent proposes, a person
//! approves, the agent files the issue itself and records its link once,
//! however many times either clicks. OpenLens posts nothing.

use std::sync::Mutex;
use std::sync::atomic::{AtomicUsize, Ordering};

use openlens_engine::candidates::{Candidate, Compared};
use openlens_engine::commands::actions::{self, ApproveInput, NextInput, ProposeInput, State};
use openlens_engine::commands::{Caller, Change, Command, Host, alerts, tickets};
use openlens_engine::{Board, Detail, Filters, FullBoard};
use openlens_featuremap::FeatureMap;
use openlens_meta::findings::{FindingSubject, FindingVersion};
use openlens_meta::{Meta, Project};
use openlens_query::{Limits, QueryEngine};

/// The subject of the action [`Shop`] starts with: its first finding's id.
pub(super) const NOTED: &str = "1";

/// A host with one open finding, on the feature `checkout`, whose board
/// has one comparison and whose GitHub keeps the calls.
pub(super) struct Shop {
    dir: tempfile::TempDir,
    meta: Meta,
    query: QueryEngine,
    calls: Mutex<Vec<(String, String)>>,
    pub(super) map: Option<FeatureMap>,
    /// Boards read until now.
    pub(super) boards: AtomicUsize,
    /// Actions stored by someone else while the board of this number is
    /// read.
    pub(super) meanwhile: Mutex<Option<(usize, String)>>,
}

impl Shop {
    pub(super) fn new() -> (Self, Project) {
        let dir = tempfile::tempdir().unwrap();
        let meta = Meta::in_memory().unwrap();
        let p = meta.create_project("shop", None).unwrap();
        let said = serde_json::json!({
            "conclusion": "painful",
            "reason": "120 of 240 started checkouts finish.",
            "next_step": "Watch the replays of the abandoned ones.",
        });
        meta.record_finding(
            &p.id,
            FindingSubject {
                kind: "feature",
                subject: "checkout",
                environment: "production",
                alone: true,
            },
            &FindingVersion {
                at: chrono::Utc::now().timestamp() - 60,
                author: "agent".into(),
                json: said.to_string(),
            },
        )
        .unwrap();
        let query = QueryEngine::new(dir.path(), Limits::default());
        let host = Self {
            dir,
            meta,
            query,
            calls: Mutex::default(),
            map: None,
            boards: AtomicUsize::new(0),
            meanwhile: Mutex::default(),
        };
        (host, p)
    }

    pub(super) fn posts(&self) -> usize {
        let calls = self.calls.lock().unwrap();
        calls.iter().filter(|(m, _)| m == "POST").count()
    }
}

impl Host for Shop {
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
        self.map.clone().map(|m| (m, 1))
    }
    async fn board(
        &self,
        project: &str,
        f: &Filters,
        m: Option<(&FeatureMap, i64)>,
    ) -> openlens_engine::Result<Board> {
        Ok(self.full_board(project, f, m).await?.home)
    }
    async fn full_board(
        &self,
        project: &str,
        _: &Filters,
        _: Option<(&FeatureMap, i64)>,
    ) -> openlens_engine::Result<FullBoard> {
        let n = self.boards.fetch_add(1, Ordering::Relaxed) + 1;
        if let Some((at, json)) = self.meanwhile.lock().unwrap().as_ref()
            && *at == n
        {
            self.meta
                .set_project_setting(project, "actions", json)
                .unwrap();
        }
        let compared = Compared::of(
            Candidate::step(
                "finish",
                "checkout",
                "people who reached its success event, in 30 days",
                ("started it", 240),
                ("reached its success event", 120),
            )
            .into_iter()
            .collect(),
        );
        Ok(FullBoard {
            detail: Detail {
                compared,
                ..Detail::default()
            },
            ..FullBoard::default()
        })
    }
    fn changes(&self, _: &str, _: &[(String, String)], _: i64) -> Vec<Change> {
        Vec::new()
    }
    fn alert_level(&self, _: &str, _: &str) -> String {
        "log".into()
    }
    async fn send_alert(
        &self,
        _: &openlens_engine::commands::alert_channels::Message,
    ) -> Vec<alerts::Delivery> {
        Vec::new()
    }
    fn github(&self, _: &str) -> Option<tickets::GitHub> {
        Some(tickets::GitHub {
            api: "https://github.invalid".into(),
            repo: "acme/shop".into(),
            token: "t".into(),
        })
    }
    async fn github_call(
        &self,
        method: &str,
        url: &str,
        _: &str,
        _: Option<serde_json::Value>,
    ) -> Result<serde_json::Value, String> {
        let mut calls = self.calls.lock().unwrap();
        calls.push((method.to_owned(), url.to_owned()));
        let n = calls.len();
        Ok(serde_json::json!({
            "number": n,
            "html_url": format!("https://github.invalid/acme/shop/issues/{n}"),
        }))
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

async fn next(h: &Shop, p: &Project) -> Vec<actions::Action> {
    let input = NextInput {
        project: p.id.clone(),
        state: None,
    };
    actions::Next::run(h, &Caller::default(), input)
        .await
        .unwrap()
        .actions
}

#[tokio::test]
async fn propose_approve_then_record_keeps_one_ticket_and_posts_nothing() {
    let (h, p) = Shop::new();
    let list = next(&h, &p).await;
    assert_eq!(list.len(), 1, "a card of the board is no action: {list:?}");
    let card = list
        .iter()
        .find(|a| a.finding.kind == "finding" && a.finding.subject == NOTED)
        .unwrap();
    assert_eq!(card.state, State::New);
    let id = card.id.clone();

    let propose = || ProposeInput {
        project: p.id.clone(),
        id: id.clone(),
        note: Some("I will look at the replays first".into()),
        prediction: None,
        host: "https://analytics.example".into(),
        ..ProposeInput::default()
    };
    for _ in 0..2 {
        let a = actions::Propose::run(&h, &Caller::default(), propose())
            .await
            .unwrap();
        assert_eq!(a.state, State::Proposed);
    }
    assert_eq!(h.posts(), 0, "a proposal posts nothing");
    let proposed: Vec<_> = next(&h, &p)
        .await
        .into_iter()
        .filter(|a| a.id == id)
        .collect();
    assert_eq!(proposed.len(), 1, "proposing twice keeps one action");
    assert_eq!(proposed[0].state, State::Proposed);
    assert!(proposed[0].draft.is_some(), "the drafted ticket is kept");

    let approve = || ApproveInput {
        project: p.id.clone(),
        id: id.clone(),
        prediction: None,
        host: "https://analytics.example".into(),
        seen: None,
    };
    for _ in 0..2 {
        let a = actions::Approve::run(&h, &Caller::default(), approve())
            .await
            .unwrap();
        assert_eq!(a.state, State::Approved);
        assert!(a.ticket.is_none(), "approving files nothing");
        assert!(a.draft.is_some(), "the agent still has the draft to file");
    }

    // The agent filed the issue with its own tools, and records its link.
    let url = "https://tracker.example/acme/shop/issues/42";
    let record = || tickets::RecordInput {
        project: p.id.clone(),
        kind: "finding".into(),
        subject: NOTED.into(),
        url: url.into(),
        number: None,
        flag: None,
        closed: None,
        prediction: None,
        host: "https://analytics.example".into(),
    };
    for _ in 0..2 {
        let t = tickets::Record::run(&h, &Caller::default(), record())
            .await
            .unwrap();
        assert_eq!(t.issue, Some((42, url.to_owned())));
    }
    assert_eq!(h.posts(), 0, "OpenLens files no issue (D-166)");
    let input = tickets::ProjectInput {
        project: p.id.clone(),
    };
    let recorded = tickets::List::run(&h, &Caller::default(), input)
        .await
        .unwrap()
        .tickets;
    assert_eq!(recorded.iter().filter(|t| t.fp == id).count(), 1);
    let after = next(&h, &p).await;
    assert!(after.iter().any(|a| a.id == id
        && a.state == State::Approved
        && a.ticket.as_ref().and_then(|t| t.url.as_deref()) == Some(url)));

    // A malformed address is refused.
    let bad = tickets::RecordInput {
        url: "javascript:alert(1)".into(),
        ..record()
    };
    assert!(
        tickets::Record::run(&h, &Caller::default(), bad)
            .await
            .is_err()
    );
}

/// With app outcomes in the map (#1077, D-171), the action of a finding on
/// a feature, and the ticket drafted from a card about it, name the outcome the feature serves;
/// without them, neither names any.
#[tokio::test]
async fn the_action_and_a_ticket_name_the_outcome_of_the_feature() {
    let (mut h, p) = Shop::new();
    let named = |list: Vec<actions::Action>| -> Vec<String> {
        list.iter()
            .find(|a| a.finding.subject == NOTED)
            .map(|a| {
                a.finding
                    .app_outcomes
                    .iter()
                    .map(|o| o.name.clone())
                    .collect()
            })
            .unwrap_or_default()
    };
    assert!(
        named(next(&h, &p).await).is_empty(),
        "no outcomes, no names"
    );
    h.map = openlens_featuremap::parse(
        "outcomes:\n  - key: buy\n    name: People buy what they came for\n    measure: success:checkout\nfeatures:\n  - key: checkout\n    name: Checkout\n    success: order_placed\n    serves: [buy]\n",
    )
    .map;
    assert!(h.map.is_some());
    assert_eq!(named(next(&h, &p).await), ["People buy what they came for"]);
    let d = tickets::draft(
        &h,
        &p,
        "insight",
        "friction:checkout",
        "https://o.example",
        None,
    )
    .await
    .unwrap();
    assert!(
        d.markdown.contains("People buy what they came for"),
        "{}",
        d.markdown
    );
    assert_eq!(d.app_outcomes.len(), 1);
    // The name of before 0.19 finds the comparison that replaced the card
    // (#1148): its numbers, and no conclusion.
    assert_eq!(d.ticket.metric.as_deref(), Some("success:checkout"));
    for says in ["50% (n = 240)", "95% interval", "concludes nothing"] {
        assert!(d.markdown.contains(says), "{says}: {}", d.markdown);
    }
    let now = tickets::draft(&h, &p, "insight", "finish:checkout", "", None).await;
    assert_eq!(now.unwrap().ticket.title, d.ticket.title);
    // Nothing compared, or no such kind: refused, with what to read.
    for (subject, says) in [
        ("finish:nothing", "`insights`"),
        ("nope:x", "The kinds are"),
    ] {
        let e = tickets::draft(&h, &p, "insight", subject, "", None)
            .await
            .unwrap_err();
        assert!(e.contains(says), "{subject}: {e}");
    }
    // #1100: every drafted ticket states a method and a time.
    for says in ["**Method:**", "**Time:**"] {
        assert!(d.markdown.contains(says), "{says}: {}", d.markdown);
    }
}

/// The ticket of a release comes from the open finding that says it
/// regressed, the newest release or not, and names no person (#1148).
#[tokio::test]
async fn a_release_ticket_is_drafted_from_its_finding() {
    let (h, p) = Shop::new();
    let conclude = |release: &str, conclusion: &str| {
        let said = serde_json::json!({
            "conclusion": conclusion,
            "reason": "The export fails.",
            "next_step": "Read its stack.",
        });
        h.meta
            .record_finding(
                &p.id,
                FindingSubject {
                    kind: "release",
                    subject: release,
                    environment: "production",
                    alone: true,
                },
                &FindingVersion {
                    at: chrono::Utc::now().timestamp(),
                    author: "Ada Lovelace".into(),
                    json: said.to_string(),
                },
            )
            .unwrap();
    };
    conclude("v1", "regressed");
    conclude("v2", "healthy");
    let d = tickets::draft(&h, &p, "release", "production:v1", "", None)
        .await
        .unwrap();
    assert_eq!(d.ticket.title, "Fix the regression of v1");
    assert_eq!(d.ticket.metric, None);
    for says in ["The export fails.", "Next step: Read its stack."] {
        assert!(d.markdown.contains(says), "{says}: {}", d.markdown);
    }
    assert!(!d.markdown.contains("Ada"), "{}", d.markdown);
    for (subject, says) in [
        ("production:v2", "says healthy"),
        ("production:v3", "record_finding"),
        ("staging:v1", "record_finding"),
    ] {
        let e = tickets::draft(&h, &p, "release", subject, "", None)
            .await
            .unwrap_err();
        assert!(e.contains(says), "{subject}: {e}");
    }
}
