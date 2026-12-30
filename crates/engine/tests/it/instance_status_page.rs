//! The instance status page (#803, D-129): off is not found, only
//! projects whose own page is on can be listed, sections follow the
//! admin's order, the banner counts the apps in each state (#1160), and a
//! project that is not selected, or whose own page is off, never appears.

use openlens_engine::commands::instance_status_page::{
    self as isp, Entry, Get, GetInput, GetPublic, MAX_PROJECTS, OneProject, PublicInput, Section,
    Set, SetInput, summary,
};
use openlens_engine::commands::status_page::{self, Component, STATES, rank, state_words};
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
async fn sections_follow_the_order_and_nothing_else_appears() {
    let (h, shop) = TestHost::new();
    let (billing, other) = three(&h, &shop.id).await;
    let i = SetInput {
        enabled: Some(true),
        title: Some("Acme services".into()),
        projects: Some(vec![entry(&shop.id, "Shop"), entry(&billing, "Billing")]),
        ..SetInput::default()
    };
    set(&h, i).await.unwrap();
    let v = public(&h).await.unwrap();
    assert_eq!(v.name, "Acme services");
    let names: Vec<&str> = v.sections.iter().map(|s| s.name.as_str()).collect();
    assert_eq!(names, ["Shop", "Billing"]);
    assert!(rank(v.sections[1].state) > rank(v.sections[0].state));
    // One app down among two is not a general outage (#1160).
    assert_eq!((v.sections[1].state, v.state), ("down", "degraded"));
    assert_eq!(v.summary.text, "1 of 2 apps is down: Billing");
    assert_eq!(v.since, None, "no single date for two apps");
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

fn section(name: &str, state: &'static str) -> Section {
    Section {
        name: name.into(),
        project: "zq-id".into(),
        url: None,
        state,
        since: Some(5),
        components: Vec::new(),
        notice: None,
    }
}

/// #1160, D-198: one app down out of several is not "Down" for all.
#[test]
fn the_banner_counts_the_apps_and_names_those_concerned() {
    const OK: &str = "operational";
    let cases: [(&[&'static str], &str, &str); 9] = [
        (&[OK, OK], OK, "All apps are working"),
        (&["down", OK, OK], "degraded", "1 of 3 apps is down: A"),
        (&["down", "down"], "down", "All apps are down"),
        (&[OK, "degraded"], "degraded", "1 of 2 apps is degraded: B"),
        (
            &["maintenance", OK],
            "maintenance",
            "Planned maintenance on 1 app",
        ),
        (&["unknown", "unknown"], "unknown", "Not checked yet"),
        (
            &[OK, OK, "unknown"],
            OK,
            "2 of 3 apps are working · 1 not checked",
        ),
        (
            &["down", "degraded", "maintenance", "unknown", OK],
            "degraded",
            "1 of 5 apps is down: A · 1 degraded · 1 under maintenance · 1 not checked",
        ),
        (
            &["down", "down", "down", "down", "down", OK],
            "degraded",
            "5 of 6 apps are down: A, B, C and 2 more",
        ),
    ];
    for (states, state, text) in cases {
        let list: Vec<Section> = states
            .iter()
            .zip(["A", "B", "C", "D", "E", "F"])
            .map(|(s, name)| section(name, s))
            .collect();
        let s = summary(&list);
        assert_eq!((s.state, s.text.as_str()), (state, text), "{states:?}");
        let counted = s.working + s.degraded + s.down + s.maintenance + s.not_checked;
        assert_eq!(counted, s.apps);
        assert!(!s.text.contains("zq-id"));
    }
    // Alone on the page, an app keeps its own words.
    for state in STATES {
        let s = summary(&[section("A", state)]);
        assert_eq!((s.state, s.text.as_str()), (state, state_words(state)));
    }
}

/// Settings that cannot be read are not the defaults: an edit of the title
/// would store the page as off, with no project.
#[tokio::test]
async fn an_edit_over_settings_that_cannot_be_read_changes_nothing() {
    let (h, shop) = TestHost::new();
    own_page(&h, &shop.id, "shop", true).await;
    let rename = || SetInput {
        title: Some("Our apps".into()),
        ..SetInput::default()
    };
    let m = h.meta();
    m.set_setting(isp::SETTING, "{\"enabled\":").unwrap();
    let r = set(&h, rename()).await;
    assert!(matches!(r, Err(Error::Storage(_))), "{r:?}");
    assert!(matches!(public(&h).await, Err(Error::Storage(_))));
    assert_eq!(
        m.setting(isp::SETTING).unwrap().as_deref(),
        Some("{\"enabled\":")
    );
    m.lose_table_for_tests("settings").unwrap();
    assert!(set(&h, rename()).await.is_err());
}

fn one(project: &str, change: OneProject) -> SetInput {
    SetInput {
        show: Some(OneProject {
            project: project.into(),
            ..change
        }),
        ..SetInput::default()
    }
}

fn on(project: &str, on: bool) -> SetInput {
    let change = OneProject {
        on: Some(on),
        ..OneProject::default()
    };
    one(project, change)
}

/// #1428: two switches used at the same moment both hold.
#[test]
fn projects_turned_on_at_the_same_moment_are_all_shown() {
    let runtime = || {
        tokio::runtime::Builder::new_current_thread()
            .enable_all()
            .build()
            .unwrap()
    };
    let (h, _) = TestHost::new();
    let ids: Vec<String> = (0..8)
        .map(|k| {
            let id = h
                .meta()
                .create_project(&format!("app {k}"), None)
                .unwrap()
                .id;
            runtime().block_on(own_page(&h, &id, &format!("app-{k}"), true));
            id
        })
        .collect();
    let start = std::sync::Barrier::new(ids.len());
    std::thread::scope(|s| {
        for id in &ids {
            let (h, start) = (&h, &start);
            s.spawn(move || {
                let rt = runtime();
                start.wait();
                rt.block_on(set(h, on(id, true))).unwrap();
            });
        }
    });
    let shown = isp::load(h.meta()).unwrap().projects;
    let mut shown: Vec<String> = shown.into_iter().map(|e| e.project).collect();
    shown.sort();
    let mut ids = ids;
    ids.sort();
    assert_eq!(shown, ids);
}

#[tokio::test]
async fn one_project_changes_alone() {
    let (h, shop) = TestHost::new();
    let (billing, other) = three(&h, &shop.id).await;
    for id in [&shop.id, &billing, &other] {
        set(&h, on(id, true)).await.unwrap();
    }
    let change = OneProject {
        name: Some("Billing".into()),
        link: Some(true),
        place: Some(1),
        ..OneProject::default()
    };
    let v = set(&h, one(&billing, change)).await.unwrap();
    let order: Vec<&str> = v
        .settings
        .projects
        .iter()
        .map(|e| e.project.as_str())
        .collect();
    assert_eq!(order, [billing.as_str(), shop.id.as_str(), other.as_str()]);
    assert_eq!(v.settings.projects[0].name, "Billing");
    assert!(v.settings.projects[0].link && !v.settings.projects[1].link);
    // Turned on again, it keeps what it has. A place past the end is the last.
    let v = set(&h, on(&billing, true)).await.unwrap();
    assert_eq!(v.settings.projects[0].name, "Billing");
    let last = OneProject {
        place: Some(usize::MAX),
        ..OneProject::default()
    };
    let v = set(&h, one(&billing, last)).await.unwrap();
    assert_eq!(v.settings.projects[2].project, billing);
    let v = set(&h, on(&billing, false)).await.unwrap();
    assert_eq!(v.settings.projects.len(), 2);
    assert!(set(&h, on(&billing, false)).await.is_ok(), "off twice");
    let shown = v.candidates.iter().find(|c| c.project == shop.id);
    assert_eq!(shown.unwrap().environments, ["production"]);
}

#[tokio::test]
async fn one_project_is_refused_like_the_list_is() {
    let (h, shop) = TestHost::new();
    own_page(&h, &shop.id, "shop", true).await;
    let bare = h.meta().create_project("bare", None).unwrap().id;
    let rename = || OneProject {
        name: Some("Shop".into()),
        ..OneProject::default()
    };
    let both = SetInput {
        projects: Some(vec![]),
        ..on(&shop.id, true)
    };
    let refused = [
        on(&bare, true),
        on("no-such-project", true),
        one(&shop.id, rename()), // not on the page yet
        both,
    ];
    for i in refused {
        let r = set(&h, i).await;
        assert!(matches!(r, Err(Error::Invalid(_))), "{r:?}");
    }
    let full: Vec<Entry> = (0..MAX_PROJECTS)
        .map(|k| entry(&format!("gone-{k}"), ""))
        .collect();
    let kept = isp::Settings {
        projects: full,
        ..isp::Settings::default()
    };
    let json = serde_json::to_string(&kept).unwrap();
    h.meta().set_setting(isp::SETTING, &json).unwrap();
    let r = set(&h, on(&shop.id, true)).await;
    assert!(
        matches!(&r, Err(Error::Invalid(m)) if m.contains("take one off")),
        "{r:?}"
    );
}
