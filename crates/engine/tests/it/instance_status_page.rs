//! The instance status page (#803, D-129): off is not found, only
//! projects whose own page is on can be listed, sections follow the
//! admin's order, the overall state is the worst section's, and a project
//! that is not selected, or whose own page is off, never appears.

use openlens_engine::commands::instance_status_page::{
    self as isp, Entry, Get, GetInput, GetPublic, MAX_PROJECTS, PublicInput, Section, Set,
    SetInput, overall,
};
use openlens_engine::commands::status_page::{self, Component, STATES, rank};
use openlens_engine::commands::{Caller, Command, Error, Host};

use super::maintenance::TestHost;

async fn own_page(h: &TestHost, project: &str, slug: &str, on: bool) {
    let input = status_page::SetInput {
        project: project.into(),
        enabled: Some(on),
        slug: Some(slug.into()),
        components: Some(vec![Component {
            environment: "production".into(),
            name: "App".into(),
            response_time: false,
        }]),
        link: None,
    };
    status_page::Set::run(h, &Caller::default(), input)
        .await
        .unwrap();
}

fn entry(project: &str, name: &str) -> Entry {
    Entry {
        project: project.into(),
        name: name.into(),
        link: false,
    }
}

async fn set(h: &TestHost, i: SetInput) -> Result<isp::View, Error> {
    Set::run(h, &Caller::default(), i).await
}

async fn public(h: &TestHost) -> Result<isp::InstancePublic, Error> {
    GetPublic::run(h, &Caller::default(), PublicInput {}).await
}

/// Two projects with their page on (shop working, billing down with an
/// open incident) and one never selected. Returns their ids.
async fn three(h: &TestHost, shop: &str) -> (String, String) {
    let m = h.meta();
    let now = chrono::Utc::now().timestamp();
    for k in 0..10 {
        m.record_check(shop, now - 60 * k, true, Some(200), Some(80), None)
            .unwrap();
    }
    let billing = m.create_project("zq billing 4471", None).unwrap();
    m.record_check(&billing.id, now - 30, false, None, None, Some("refused"))
        .unwrap();
    m.start_incident(&billing.id, "down", now - 600, "HTTP 502 from 10.1.2.3")
        .unwrap();
    let other = m.create_project("zq other 9902", None).unwrap();
    own_page(h, shop, "shop", true).await;
    own_page(h, &billing.id, "billing", true).await;
    own_page(h, &other.id, "other", true).await;
    (billing.id, other.id)
}

#[tokio::test]
async fn off_or_empty_is_not_found() {
    let (h, shop) = TestHost::new();
    three(&h, &shop.id).await;
    assert_eq!(public(&h).await, Err(Error::NotFound), "off by default");
    let on = SetInput {
        enabled: Some(true),
        ..SetInput::default()
    };
    set(&h, on).await.unwrap();
    assert_eq!(public(&h).await, Err(Error::NotFound), "no project");
}

#[tokio::test]
async fn only_projects_whose_own_page_is_on_can_be_listed_and_at_most_the_cap() {
    let (h, shop) = TestHost::new();
    let bare = h.meta().create_project("bare", None).unwrap();
    let pick = |ids: Vec<Entry>| SetInput {
        projects: Some(ids),
        ..SetInput::default()
    };
    let r = set(&h, pick(vec![entry(&bare.id, "")])).await;
    assert!(matches!(r, Err(Error::Invalid(_))), "{r:?}");
    let r = set(&h, pick(vec![entry("no-such-project", "")])).await;
    assert!(matches!(r, Err(Error::Invalid(_))), "{r:?}");
    own_page(&h, &shop.id, "shop", true).await;
    let twice = vec![entry(&shop.id, ""), entry(&shop.id, "again")];
    assert!(set(&h, pick(twice)).await.is_err());
    let many: Vec<Entry> = (0..=MAX_PROJECTS).map(|_| entry(&shop.id, "")).collect();
    assert!(set(&h, pick(many)).await.is_err());
    let v = set(&h, pick(vec![entry(&shop.id, "")])).await.unwrap();
    assert_eq!(v.settings.projects.len(), 1);
    for t in openlens_testkit::hostile_texts() {
        let i = SetInput {
            title: Some(t.clone()),
            ..SetInput::default()
        };
        if let Ok(v) = set(&h, i).await {
            assert!(!v.settings.title.chars().any(char::is_control), "{t:?}");
        }
    }
}

#[tokio::test]
async fn sections_follow_the_order_the_worst_state_wins_and_nothing_else_appears() {
    let (h, shop) = TestHost::new();
    let (billing, other) = three(&h, &shop.id).await;
    let i = SetInput {
        enabled: Some(true),
        title: Some("Acme services".into()),
        projects: Some(vec![entry(&shop.id, "Shop"), entry(&billing, "Billing")]),
    };
    set(&h, i).await.unwrap();
    let v = public(&h).await.unwrap();
    assert_eq!(v.name, "Acme services");
    let names: Vec<&str> = v.sections.iter().map(|s| s.name.as_str()).collect();
    assert_eq!(names, ["Shop", "Billing"]);
    assert!(rank(v.sections[1].state) > rank(v.sections[0].state));
    assert_eq!(v.state, v.sections[1].state);
    let json = serde_json::to_string(&v).unwrap();
    for inside in [
        shop.id.as_str(),
        billing.as_str(),
        other.as_str(),
        "zq ",
        "10.1.2.3",
        "HTTP 502",
        "refused",
    ] {
        assert!(!json.contains(inside), "{inside:?} leaked: {json}");
    }

    // Billing's own page off: its section goes, it stays selected.
    own_page(&h, &billing, "billing", false).await;
    let v = public(&h).await.unwrap();
    assert_eq!(v.sections.len(), 1);
    let view = Get::run(&h, &Caller::default(), GetInput {}).await.unwrap();
    assert_eq!(view.hidden, vec![billing.clone()]);
    // Saving the same list again keeps it, page off or not.
    let again = SetInput {
        projects: Some(vec![entry(&shop.id, "Shop"), entry(&billing, "Billing")]),
        ..SetInput::default()
    };
    assert!(set(&h, again).await.is_ok());
    // Back on: back on the page.
    own_page(&h, &billing, "billing", true).await;
    assert_eq!(public(&h).await.unwrap().sections.len(), 2);
}

fn section(state: &'static str, since: Option<i64>) -> Section {
    Section {
        name: state.into(),
        project: String::new(),
        url: None,
        state,
        since,
        components: Vec::new(),
        notice: None,
    }
}

#[test]
fn the_overall_state_is_the_worst_section_and_since_its_earliest_start() {
    for (k, worse) in STATES.iter().enumerate() {
        for calmer in &STATES[..k] {
            let s = [section(calmer, Some(5)), section(worse, Some(20))];
            assert_eq!(overall(&s).0, *worse);
        }
    }
    let s = [section("down", Some(30)), section("down", Some(10))];
    assert_eq!(overall(&s), ("down", Some(10)));
    let s = [
        section("operational", Some(30)),
        section("operational", Some(10)),
    ];
    assert_eq!(
        overall(&s),
        ("operational", Some(30)),
        "the last incident's end"
    );
}
