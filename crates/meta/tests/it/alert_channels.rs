//! Alert channels (#800, D-128): the upgrade of a project's single webhook
//! and ntfy topic, and the bounds of the channels and their log.

use openlens_meta::alert_channels::{KEEP_DELIVERIES, MAX_CHANNELS};
use openlens_meta::{AlertChannel, AlertDelivery, Meta};

fn channel(project: &str, kind: &str, target: &str) -> AlertChannel {
    AlertChannel {
        id: 0,
        project: project.into(),
        kind: kind.into(),
        target: target.into(),
        label: String::new(),
        created_at: 1,
        config: "{}".into(),
    }
}

#[test]
fn an_upgrade_moves_a_projects_webhook_and_topic_into_its_channels_in_replace_mode() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("meta.db");
    let (with, without) = {
        let m = Meta::open(&path).unwrap();
        let a = m.create_project("Journal", None).unwrap();
        let b = m.create_project("Kanban", None).unwrap();
        m.set_project_setting(
            &a.id,
            "alerts",
            r#"{"down":false,"webhook":"https://hooks.example/secret","ntfy":"ops-alerts"}"#,
        )
        .unwrap();
        m.set_project_setting(&b.id, "alerts", r#"{"traffic":false,"webhook":""}"#)
            .unwrap();
        (a.id, b.id)
    };
    let m = Meta::open(&path).unwrap();
    let moved = m.alert_channels(&with).unwrap();
    let mut kinds: Vec<&str> = moved.iter().map(|c| c.kind.as_str()).collect();
    kinds.sort_unstable();
    assert_eq!(kinds, ["ntfy", "webhook"]);
    assert!(
        !m.alert_inherit(&with).unwrap(),
        "a project that had its own channel keeps it alone: nothing changes on upgrade"
    );
    assert!(m.alert_inherit(&without).unwrap(), "the others inherit");
    assert!(m.alert_channels(&without).unwrap().is_empty());
    let settings = m.project_setting(&with, "alerts").unwrap().unwrap();
    assert!(
        !settings.contains("webhook") && settings.contains("\"down\":false"),
        "the other settings stay: {settings}"
    );
    drop(m);
    // Opening again moves nothing twice.
    let m = Meta::open(&path).unwrap();
    assert_eq!(m.alert_channels(&with).unwrap().len(), moved.len());
}

#[test]
fn channels_are_bounded_per_scope_and_their_log_keeps_the_latest_attempts() {
    let m = Meta::in_memory().unwrap();
    let p = m.create_project("Journal", None).unwrap();
    for i in 0..MAX_CHANNELS {
        m.add_alert_channel(&channel("", "ntfy", &format!("topic-{i}")))
            .unwrap();
    }
    assert!(
        m.add_alert_channel(&channel("", "ntfy", "one-more"))
            .is_err(),
        "the instance is full"
    );
    let id = m
        .add_alert_channel(&channel(&p.id, "webhook", "https://hooks.example/a"))
        .unwrap();
    for at in 0..(KEEP_DELIVERIES + 5) {
        let d = AlertDelivery {
            at,
            project: p.id.clone(),
            rule: "down".into(),
            attempt: 1,
            status: Some(200),
            error: None,
            excerpt: None,
        };
        m.record_alert_delivery(id, &d).unwrap();
    }
    let log = m.alert_deliveries(id).unwrap();
    assert_eq!(i64::try_from(log.len()).unwrap(), KEEP_DELIVERIES);
    assert!(log[0].at > log[log.len() - 1].at, "newest first");
    assert!(m.delete_project(&p.id).unwrap());
    assert!(m.alert_channel(id).unwrap().is_none());
    assert!(m.alert_deliveries(id).unwrap().is_empty());
    assert_eq!(
        i64::try_from(m.alert_channels("").unwrap().len()).unwrap(),
        MAX_CHANNELS
    );
}

#[test]
fn an_upgrade_leaves_only_the_server_of_a_channel_in_the_audit_log() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("meta.db");
    {
        let m = Meta::open(&path).unwrap();
        for (action, detail) in [
            (
                "alert_channels.add",
                "#1 hooks.example?token=a/…wxyz (slack)",
            ),
            ("alert_channels.update", "#2 hooks.example#b (json)"),
            ("alert_channels.add", "#3 hooks.example/…wxyz (json)"),
            ("alert_channels.remove", "#3"),
            ("goal.remove", "why? (no)"),
        ] {
            m.audit("owner", None, action, detail).unwrap();
        }
    }
    let m = Meta::open(&path).unwrap();
    let log = m.audit_log(10).unwrap();
    let details: Vec<&str> = log.iter().rev().map(|e| e.4.as_str()).collect();
    let want = [
        "#1 hooks.example (slack)",
        "#2 hooks.example (json)",
        "#3 hooks.example/…wxyz (json)",
        "#3",
        "why? (no)",
    ];
    assert_eq!(details, want);
}

#[test]
fn the_alert_emails_are_kept_per_project_and_go_with_it() {
    let m = Meta::in_memory().unwrap();
    let a = m.create_project("Journal", None).unwrap().id;
    let b = m.create_project("Kanban", None).unwrap().id;
    let email = |project: &str, at: i64| AlertDelivery {
        at,
        project: project.into(),
        rule: "down".into(),
        attempt: 1,
        status: None,
        error: None,
        excerpt: None,
    };
    m.record_alert_email(&email(&b, 1)).unwrap();
    for at in 0..KEEP_DELIVERIES + 5 {
        m.record_alert_email(&email(&a, at)).unwrap();
    }
    let kept = m.alert_emails(&a).unwrap();
    assert_eq!(kept.len(), usize::try_from(KEEP_DELIVERIES).unwrap());
    assert_eq!(kept[0].at, KEEP_DELIVERIES + 4, "the newest first");
    assert_eq!(m.alert_emails(&b).unwrap().len(), 1, "its own log");
    assert!(m.delete_project(&a).unwrap());
    // An email that was on its way when the project went leaves nothing.
    m.record_alert_email(&email(&a, 99)).unwrap();
    assert!(m.alert_emails(&a).unwrap().is_empty());
    assert_eq!(m.alert_emails(&b).unwrap().len(), 1);
}
