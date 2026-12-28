use super::*;

fn map() -> FeatureMap {
    openlens_featuremap::parse(
        "features:\n  - key: export\n    name: Export\n    paths: [src/export/**]\n  - key: search\n    name: Search\n    paths: [src/search/**]\n",
    )
    .map
    .unwrap()
}

fn files(v: &[&str]) -> Vec<String> {
    v.iter().map(|s| (*s).to_owned()).collect()
}

#[test]
fn files_match_features_and_the_rest_is_named_up_to_a_limit() {
    let m = map();
    let one = matched(&m, &files(&["src/search/a.rs", "docs/x.md"]));
    assert_eq!(one.state(), State::Touched);
    assert_eq!(one.features, [("search".to_owned(), 1)]);
    assert_eq!(one.unmatched_files, ["docs/x.md"]);
    let many: Vec<String> = (0..MAX_UNMATCHED + 5)
        .map(|i| format!("docs/{i}.md"))
        .collect();
    let none = matched(&m, &many);
    assert_eq!(none.state(), State::NoFeature);
    assert_eq!(none.unmatched, many.len());
    assert_eq!(none.unmatched_files.len(), MAX_UNMATCHED);
    let bare = openlens_featuremap::parse("features:\n  - key: a\n    name: A\n")
        .map
        .unwrap();
    let r = matched(&bare, &files(&["src/a.rs"]));
    assert_eq!(r.state(), State::NoPaths);
    assert!(r.unmatched_files.is_empty(), "says nothing about the map");
}

fn guardrail(measure: &str, baseline: Option<f64>, interval: Option<(f64, f64)>) -> Guardrail {
    Guardrail {
        feature: "export".into(),
        measure: measure.into(),
        label: "Label".into(),
        baseline,
        sample: 40,
        interval,
        target: Some(0.9),
    }
}

/// A number always comes with its sample, and a share with its interval.
#[test]
fn a_guardrail_says_its_value_sample_interval_and_target() {
    let g = guardrail("completion", Some(0.8), Some((0.65, 0.9))).value();
    assert_eq!(
        g,
        "80% of 40 sessions (95% interval 65% to 90%), target 90%"
    );
    let none = guardrail("completion", None, None).value();
    assert!(none.starts_with("not measured yet"), "{none}");
    let rating = guardrail("rating", Some(4.0), None).value();
    assert!(rating.contains("over 40 ratings"), "{rating}");
}

fn impact(state: State) -> Impact {
    Impact {
        project: "p".into(),
        environment: "production".into(),
        days: DAYS,
        state,
        summary: summary(state, 1, 2, &Reach::default()),
        guardrails: vec![guardrail("completion", Some(0.8), Some((0.65, 0.9)))],
        features: vec![Touched {
            key: "export".into(),
            name: "Export".into(),
            files: 1,
            users: 4,
            accounts: 1,
        }],
        features_more: 0,
        reach: Reach::default(),
        files: 2,
        unmatched: 1,
        unmatched_files: vec!["a`b\n# Title @someone".into()],
        skipped: 0,
        notes: Vec::new(),
        markdown: String::new(),
    }
}

/// A file name cannot leave its code span: no heading, no mention.
#[test]
fn a_hostile_file_name_stays_in_its_code_span() {
    let text = markdown(&impact(State::Touched));
    assert!(text.contains("- `a'b # Title @someone`\n"), "{text}");
    assert!(!text.contains("\n# Title"), "{text}");
    assert!(text.contains("Read first after the release"), "{text}");
    let none = markdown(&impact(State::NoFeature));
    assert!(none.contains("touches no feature"), "{none}");
    assert!(!none.contains("Read first"), "{none}");
}

/// What a release keeps fits its row at the largest, and has no file name.
#[test]
fn what_is_recorded_fits_its_row() {
    let mut i = impact(State::Touched);
    let (g, f) = (i.guardrails[0].clone(), i.features[0].clone());
    let key = "k".repeat(64);
    i.guardrails = (0..MAX_WATCHED * 5)
        .map(|_| Guardrail {
            feature: key.clone(),
            ..g.clone()
        })
        .collect();
    i.features = (0..MAX_FEATURES)
        .map(|_| Touched {
            key: key.clone(),
            ..f.clone()
        })
        .collect();
    let armed = Armed::of(&i, "aaaaaaa1", 0);
    let body = serde_json::to_string(&armed).unwrap();
    assert!(body.len() <= openlens_meta::release_impacts::MAX_BODY);
    assert!(!body.contains("Title"), "no file name: {body}");
    assert_eq!(serde_json::from_str::<Armed>(&body).unwrap(), armed);
}
