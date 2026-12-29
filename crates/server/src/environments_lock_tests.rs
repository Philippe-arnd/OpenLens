//! The rules' write lock (#831): the upgrade seed's merge and a rule saved
//! at the same time both survive.

#![allow(clippy::unwrap_used)]

use std::sync::{Arc, Mutex};

use super::*;

fn state(dir: &std::path::Path) -> (AppState, String) {
    let meta = openlens_meta::Meta::in_memory().unwrap();
    let project = meta.create_project("Raced", None).unwrap();
    let (writer, _) =
        openlens_storage::Writer::open(dir, openlens_storage::FlushPolicy::default()).unwrap();
    let state = AppState {
        meta: Arc::new(meta),
        writer: Arc::new(Mutex::new(writer)),
        query: openlens_query::QueryEngine::new(dir, openlens_query::Limits::default()),
        data_dir: dir.to_path_buf(),
        admin_token_hash: "x".into(),
        session_key: "k".into(),
        boards: Default::default(),
        flushing: Default::default(),
        metrics: Default::default(),
        disk_space: crate::disk_space,
        session_gen: Default::default(),
        caches: Default::default(),
    };
    (state, project.id)
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_rule_saved_while_the_seed_stores_its_rules_survives() {
    let dir = tempfile::tempdir().unwrap();
    let (state, project) = state(dir.path());
    for i in 0..20 {
        let mut seed = Rules::default();
        env::set_environment_rule(&mut seed, &format!("seed-{i}.example.com"), "production")
            .unwrap();
        let c = RuleChange {
            environment_rule: Some(env::Rule {
                host: format!("form-{i}.example.com"),
                env: "staging".into(),
            }),
            ..Default::default()
        };
        let (s1, p1) = (state.clone(), project.clone());
        let (s2, p2) = (state.clone(), project.clone());
        let (seeded, saved) = tokio::join!(
            tokio::task::spawn_blocking(move || merge_seed(&s1, &p1, &seed)),
            tokio::task::spawn_blocking(move || change(&s2, &p2, &c).map(|_| ())),
        );
        seeded.unwrap().unwrap();
        saved.unwrap().unwrap();
        // Every rule written so far, by either side, is still stored.
        let rules = load(&state, &project).unwrap().rules;
        for j in 0..=i {
            assert_eq!(
                rules.lookup(&format!("form-{j}.example.com")),
                Some("staging"),
                "round {i}: {rules:?}"
            );
            assert_eq!(
                rules.lookup(&format!("seed-{j}.example.com")),
                Some("production"),
                "round {i}: {rules:?}"
            );
        }
    }
}

/// Rules that cannot be read are not an empty list: nothing is changed, and
/// no past event is moved to where an empty list would put it.
#[tokio::test]
async fn nothing_is_done_with_rules_that_cannot_be_read() {
    let dir = tempfile::tempdir().unwrap();
    let (state, project) = state(dir.path());
    state.meta.lose_table_for_tests("settings").unwrap();
    let rule = env::Rule {
        host: "app.example.com".into(),
        env: "production".into(),
    };
    let c = RuleChange {
        environment_rule: Some(rule),
        ..Default::default()
    };
    let refused = change(&state, &project, &c).unwrap_err();
    assert_eq!(refused.0, StatusCode::SERVICE_UNAVAILABLE);
    let req = RelabelRequest {
        host: "app.example.com".into(),
        ..Default::default()
    };
    let refused = relabel(&state, &project, &req).unwrap_err();
    assert_eq!(refused.0, StatusCode::SERVICE_UNAVAILABLE);
    assert!(read(&state, &project).is_err(), "nor kept as empty");
}
