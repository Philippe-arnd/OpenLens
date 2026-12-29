//! Alert channels (#800, D-128): an instance channel serves every project
//! that inherits it, a project may replace it, a project never touches
//! another's channels, and a test lands in the channel's log.

use openlens_engine::commands::alert_channels::{
    self as ch, AddInput, ChannelInput, InheritInput, ListInput,
};
use openlens_engine::commands::{Caller, Command, Error, Host};

use crate::maintenance::TestHost;

async fn add(h: &TestHost, project: Option<&str>, target: &str) -> Result<ch::ChannelView, Error> {
    let input = AddInput {
        project: project.map(str::to_owned),
        target: target.into(),
        ..AddInput::default()
    };
    ch::Add::run(h, &Caller::default(), input).await
}

async fn listed(h: &TestHost, project: &str) -> ch::Listing {
    let input = ListInput {
        project: Some(project.to_owned()),
    };
    ch::List::run(h, &Caller::default(), input).await.unwrap()
}

#[tokio::test]
async fn an_instance_channel_serves_a_project_until_it_replaces_it() {
    let (h, p) = TestHost::new();
    let secret = "https://hooks.example.com/services/T0/B0/very-secret-path";
    let inst = add(&h, None, secret).await.unwrap();
    assert!(!inst.target.contains("very-secret"), "{}", inst.target);
    let l = listed(&h, &p.id).await;
    assert_eq!(l.inherit, Some(true));
    assert!(
        l.channels
            .iter()
            .any(|c| c.id == inst.id && c.inherited && c.active)
    );
    assert_eq!(ch::effective(h.meta(), &p.id).len(), 1);

    let own = add(&h, Some(&p.id), "ops-phone").await.unwrap();
    assert_eq!(own.kind, ch::NTFY, "a topic name is an ntfy channel");
    assert_eq!(
        ch::effective(h.meta(), &p.id).len(),
        2,
        "its own adds to the instance's"
    );

    let off = InheritInput {
        project: p.id.clone(),
        inherit: false,
    };
    ch::SetInherit::run(&h, &Caller::default(), off)
        .await
        .unwrap();
    let served: Vec<i64> = ch::effective(h.meta(), &p.id)
        .iter()
        .map(|c| c.id)
        .collect();
    assert_eq!(served, [own.id], "replaced: only its own");
    let l = listed(&h, &p.id).await;
    assert!(
        l.channels.iter().any(|c| c.id == inst.id && !c.active),
        "the instance channel is listed, not active"
    );
}

#[tokio::test]
async fn a_project_cannot_change_another_scopes_channel_nor_a_limited_caller_the_instance() {
    let (h, p) = TestHost::new();
    let other = h.meta().create_project("blog", None).unwrap();
    let theirs = add(&h, Some(&other.id), "https://hooks.example.com/blog")
        .await
        .unwrap();
    let inst = add(&h, None, "https://hooks.example.com/all")
        .await
        .unwrap();
    for id in [theirs.id, inst.id] {
        let input = ChannelInput {
            project: Some(p.id.clone()),
            id,
        };
        assert!(
            ch::Remove::run(&h, &Caller::default(), input)
                .await
                .is_err(),
            "channel {id} is not the project's"
        );
    }
    let limited = Caller {
        projects: Some(vec![p.id.clone()]),
        ..Caller::default()
    };
    let input = AddInput {
        target: "https://hooks.example.com/x".into(),
        ..AddInput::default()
    };
    assert!(ch::Add::run(&h, &limited, input).await.is_err());
    let all = ch::List::run(&h, &limited, ListInput::default())
        .await
        .unwrap();
    assert!(
        all.channels
            .iter()
            .all(|c| c.project.as_deref() != Some(other.id.as_str())),
        "a limited caller does not see another project's channels"
    );
    assert!(
        add(&h, Some(&p.id), "http://plain.example/x")
            .await
            .is_err()
    );
}

#[tokio::test]
async fn a_test_is_recorded_in_the_channels_log() {
    let (h, p) = TestHost::new();
    let inst = add(&h, None, "https://hooks.example.com/all")
        .await
        .unwrap();
    let input = ChannelInput {
        project: Some(p.id.clone()),
        id: inst.id,
    };
    let got = ch::Test::run(&h, &Caller::default(), input).await.unwrap();
    assert!(
        got.attempt.error.is_some(),
        "this host sends nothing and says so"
    );
    let l = listed(&h, &p.id).await;
    let c = l.channels.iter().find(|c| c.id == inst.id).unwrap();
    assert_eq!(c.log.len(), 1);
    assert_eq!(c.log[0].rule, "test");
    assert_eq!(c.log[0].project, p.id);
}

#[tokio::test]
async fn a_key_and_header_values_are_stored_never_listed_and_kept_by_an_edit_without_them() {
    let (h, p) = TestHost::new();
    let input = AddInput {
        project: Some(p.id.clone()),
        target: "https://events.pagerduty.com/v2/enqueue".into(),
        key: Some("routing-key-that-is-secret".into()),
        headers: Some(vec![ch::Header {
            name: "Authorization".into(),
            value: "Bearer header-value-that-is-secret".into(),
        }]),
        ..AddInput::default()
    };
    let added = ch::Add::run(&h, &Caller::default(), input).await.unwrap();
    assert_eq!(
        added.delivery.format, "pagerduty",
        "detected from the address"
    );
    assert!(added.delivery.key_set);
    let shown = serde_json::to_string(&listed(&h, &p.id).await).unwrap();
    assert!(
        !shown.contains("that-is-secret"),
        "no secret is listed: {shown}"
    );
    assert!(shown.contains("Authorization"), "the header's name is");

    let relabel = ch::UpdateInput {
        project: Some(p.id.clone()),
        id: added.id,
        label: Some("on call".into()),
        ..ch::UpdateInput::default()
    };
    let kept = ch::Update::run(&h, &Caller::default(), relabel)
        .await
        .unwrap();
    assert!(kept.delivery.key_set && kept.delivery.headers.len() == 1);

    let without_key = AddInput {
        project: Some(p.id.clone()),
        target: "https://api.opsgenie.com".into(),
        ..AddInput::default()
    };
    assert!(
        ch::Add::run(&h, &Caller::default(), without_key)
            .await
            .is_err(),
        "Opsgenie needs its key"
    );
}

#[tokio::test]
async fn an_instance_channel_routed_to_other_projects_does_not_serve_this_one() {
    let (h, shop) = TestHost::new();
    let blog = h.meta().create_project("blog", None).unwrap();
    let routed = |projects: Vec<String>| ch::Routing {
        projects,
        ..ch::Routing::default()
    };
    let input = AddInput {
        target: "https://hooks.example.com/services/T0/B0/blog-only".into(),
        routing: Some(routed(vec![blog.id.clone()])),
        ..AddInput::default()
    };
    let c = ch::Add::run(&h, &Caller::default(), input).await.unwrap();
    assert_eq!(c.delivery.routing.projects, vec![blog.id.clone()]);
    let l = listed(&h, &shop.id).await;
    assert!(
        l.channels.iter().any(|x| x.id == c.id && !x.active),
        "shown, but it does not serve the shop"
    );
    let down = |project: &str| ch::Message {
        project: project.to_owned(),
        rule: "down".into(),
        ..ch::Message::default()
    };
    assert!(ch::routing::routed(h.meta(), &down(&shop.id)).is_empty());
    assert_eq!(ch::routing::routed(h.meta(), &down(&blog.id)).len(), 1);

    // A project's own channel takes no project list; an unknown project
    // is refused.
    let own = AddInput {
        project: Some(shop.id.clone()),
        target: "ops-phone".into(),
        routing: Some(routed(vec![blog.id.clone()])),
        ..AddInput::default()
    };
    assert!(matches!(
        ch::Add::run(&h, &Caller::default(), own).await,
        Err(Error::Invalid(_))
    ));
    let unknown = AddInput {
        target: "ops-phone".into(),
        routing: Some(routed(vec!["nope".into()])),
        ..AddInput::default()
    };
    assert!(matches!(
        ch::Add::run(&h, &Caller::default(), unknown).await,
        Err(Error::Invalid(_))
    ));
}

#[tokio::test]
async fn a_target_on_another_server_never_takes_the_stored_key_and_headers() {
    let (h, p) = TestHost::new();
    let header = || ch::Header {
        name: "Authorization".into(),
        value: "Bearer the-stored-one".into(),
    };
    let input = AddInput {
        project: Some(p.id.clone()),
        target: "https://hooks.example.com/a".into(),
        key: Some("the-stored-signing-key".into()),
        headers: Some(vec![header()]),
        ..AddInput::default()
    };
    let c = ch::Add::run(&h, &Caller::default(), input).await.unwrap();
    let to = |target: &str| ch::UpdateInput {
        project: Some(p.id.clone()),
        id: c.id,
        target: Some(target.into()),
        ..ch::UpdateInput::default()
    };
    let stored = || h.meta().alert_channel(c.id).unwrap().unwrap();

    let moved = ch::Update::run(&h, &Caller::default(), to("https://hooks.example.com/b"))
        .await
        .unwrap();
    assert!(
        moved.delivery.key_set && moved.delivery.headers.len() == 1,
        "another path of the same server keeps them"
    );

    let elsewhere = "https://hooks.example.org/a";
    let before = stored();
    let only_the_key = ch::UpdateInput {
        key: Some("a-new-signing-key".into()),
        ..to(elsewhere)
    };
    let only_the_headers = ch::UpdateInput {
        headers: Some(Vec::new()),
        ..to(elsewhere)
    };
    for refused in [to(elsewhere), only_the_key, only_the_headers] {
        let got = ch::Update::run(&h, &Caller::default(), refused).await;
        assert!(matches!(got, Err(Error::Invalid(_))), "{got:?}");
        assert_eq!(stored(), before, "nothing is stored");
    }

    let given_again = ch::UpdateInput {
        key: Some(String::new()),
        headers: Some(vec![header()]),
        ..to(elsewhere)
    };
    let c = ch::Update::run(&h, &Caller::default(), given_again)
        .await
        .unwrap();
    assert!(!c.delivery.key_set && c.delivery.headers.len() == 1);
    assert_eq!(stored().target, elsewhere);
}

#[tokio::test]
async fn a_limited_caller_sees_an_instance_channel_without_the_other_projects() {
    let (h, shop) = TestHost::new();
    let blog = h.meta().create_project("blog", None).unwrap();
    let instance = |target: &str, projects: Vec<String>| AddInput {
        target: target.into(),
        routing: Some(ch::Routing {
            projects,
            ..ch::Routing::default()
        }),
        ..AddInput::default()
    };
    let everyone = Caller::default();
    let both = instance(
        "https://hooks.example.com/both",
        vec![shop.id.clone(), blog.id.clone()],
    );
    let both = ch::Add::run(&h, &everyone, both).await.unwrap().id;
    let theirs = instance("https://hooks.example.com/blog", vec![blog.id.clone()]);
    let theirs = ch::Add::run(&h, &everyone, theirs).await.unwrap().id;
    let failed = ch::Attempt {
        status: Some(503),
        error: Some("HTTP 503".into()),
        ..ch::Attempt::default()
    };
    for (project, rule) in [(&shop.id, "down"), (&blog.id, "rule:checkout")] {
        let msg = ch::Message {
            project: project.clone(),
            rule: rule.into(),
            ..ch::Message::default()
        };
        ch::record(h.meta(), both, &msg, 1, &failed);
    }

    let limited = Caller {
        projects: Some(vec![shop.id.clone()]),
        ..Caller::default()
    };
    for project in [Some(shop.id.clone()), None] {
        let l = ch::List::run(&h, &limited, ListInput { project })
            .await
            .unwrap();
        assert!(l.channels.iter().all(|c| c.id != theirs));
        let c = l.channels.iter().find(|c| c.id == both).unwrap();
        assert_eq!(c.delivery.routing.projects, std::slice::from_ref(&shop.id));
        assert_eq!(c.log.len(), 1);
        assert_eq!(c.log[0].project, shop.id);
        assert_eq!(
            c.failed_in_a_row, 2,
            "how the channel itself does is still said"
        );
        let shown = serde_json::to_string(&l).unwrap();
        assert!(
            !shown.contains(&blog.id) && !shown.contains("checkout"),
            "{shown}"
        );
    }
    let all = listed(&h, &shop.id).await;
    assert!(all.channels.iter().any(|c| c.id == theirs && !c.active));
    let c = all.channels.iter().find(|c| c.id == both).unwrap();
    assert_eq!(c.log.len(), 2, "who may see every project sees every line");
}

#[tokio::test]
async fn a_project_tests_only_the_instance_channels_that_serve_it() {
    let (h, shop) = TestHost::new();
    let blog = h.meta().create_project("blog", None).unwrap();
    let input = AddInput {
        target: "https://hooks.example.com/blog".into(),
        routing: Some(ch::Routing {
            projects: vec![blog.id.clone()],
            ..ch::Routing::default()
        }),
        ..AddInput::default()
    };
    let id = ch::Add::run(&h, &Caller::default(), input)
        .await
        .unwrap()
        .id;
    let test = |project: &str| ChannelInput {
        project: Some(project.to_owned()),
        id,
    };
    let refused = ch::Test::run(&h, &Caller::default(), test(&shop.id)).await;
    assert!(matches!(refused, Err(Error::Invalid(_))), "{refused:?}");
    assert!(
        ch::Test::run(&h, &Caller::default(), test(&blog.id))
            .await
            .is_ok()
    );
}

#[tokio::test]
async fn a_notice_that_nothing_ends_pages_no_incident_tool() {
    let (h, p) = TestHost::new();
    for target in ["https://api.opsgenie.com", "https://events.pagerduty.com"] {
        let input = AddInput {
            project: Some(p.id.clone()),
            target: target.into(),
            key: Some("the-key-of-the-tool".into()),
            ..AddInput::default()
        };
        ch::Add::run(&h, &Caller::default(), input).await.unwrap();
    }
    let phone = add(&h, Some(&p.id), "ops-phone").await.unwrap();
    let to = |rule: &str, resolved: bool| {
        let msg = ch::Message {
            project: p.id.clone(),
            rule: rule.into(),
            resolved,
            ..ch::Message::default()
        };
        ch::routing::routed(h.meta(), &msg)
    };
    for notice in ["maintenance", "announcement", "order:1"] {
        let ids: Vec<i64> = to(notice, false).iter().map(|c| c.id).collect();
        assert_eq!(ids, [phone.id], "{notice}");
        assert_eq!(to(notice, true).len(), 3, "{notice}: its end closes");
    }
    for alert in ["down", "cert", "rule:silence", "job:nightly:missed", "test"] {
        assert_eq!(to(alert, false).len(), 3, "{alert}");
    }
}
