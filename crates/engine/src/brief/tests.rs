use super::*;

fn map() -> FeatureMap {
    openlens_featuremap::parse(
        "features:\n  - key: export\n    name: Export\n    success: exported\n    renamed_from: [pdf]\n    paths: [src/export/**]\n    server: ['POST /api/export']\n  - key: search\n    name: Search\n    paths: [src/search/**, src/shared/**]\n  - key: share\n    name: Share\n    paths: [src/shared/**]\n  - key: settings\n    name: Settings\n",
    )
    .map
    .unwrap()
}

fn files(v: &[&str]) -> Vec<String> {
    v.iter().map(|s| (*s).to_owned()).collect()
}

/// The feature asked comes first, then the most files; a file in no
/// feature is named; a former key counts and an unknown one says why.
#[test]
fn files_and_the_feature_asked_resolve_in_order() {
    let m = map();
    let r = resolve(
        &m,
        Some("pdf"),
        &files(&[
            "src/shared/a.rs",
            "src/shared/b.rs",
            "README.md",
            "src/search/x.rs",
        ]),
    )
    .unwrap();
    assert_eq!(
        r.features,
        [
            ("export".to_owned(), 0),
            ("search".to_owned(), 3),
            ("share".to_owned(), 2)
        ]
    );
    assert_eq!(r.unmatched, ["README.md"]);
    assert_eq!(r.with_paths, 3);
    let err = resolve(&m, Some("ghost"), &[]).unwrap_err();
    assert!(err.contains("no feature `ghost`"), "{err}");
    // Past the limit, files are not read.
    let many: Vec<String> = (0..MAX_FILES + 5)
        .map(|i| format!("src/export/{i}.rs"))
        .collect();
    assert_eq!(
        resolve(&m, None, &many).unwrap().features,
        [("export".to_owned(), MAX_FILES)]
    );
}

#[test]
fn notes_say_what_the_files_lack() {
    let m = map();
    let one = resolve(&m, None, &files(&["README.md"])).unwrap();
    let n = notes(&one, 1, &[]);
    assert!(
        n.iter()
            .any(|x| x.starts_with("1 file belongs to no feature")),
        "{n:?}"
    );
    let two = resolve(&m, None, &files(&["README.md", "docs/a.md"])).unwrap();
    assert!(
        notes(&two, 2, &[])
            .iter()
            .any(|x| x.starts_with("2 files belong to no feature"))
    );
    let bare = openlens_featuremap::parse("features:\n  - key: a\n    name: A\n")
        .map
        .unwrap();
    let r = resolve(&bare, None, &files(&["src/a.rs"])).unwrap();
    let n = notes(&r, 1, &[("a".to_owned(), "timeout".to_owned())]);
    assert!(
        n.iter()
            .any(|x| x.contains("No feature of the map declares `paths`")),
        "{n:?}"
    );
    assert!(
        n.iter()
            .any(|x| x.contains("`a` could not be read: timeout")),
        "{n:?}"
    );
    assert!(n.iter().all(|x| !x.contains("belong")), "{n:?}");
}

fn goal(kpi: &str) -> crate::goals::Goal {
    crate::goals::Goal {
        id: kpi.to_owned(),
        kpi: kpi.to_owned(),
        target: 0.8,
        up: true,
        deadline: "2027-03-01".into(),
        owner: String::new(),
        baseline: 0.7,
        created: "2026-12-01".into(),
        guardrails: Vec::new(),
        releases: None,
        releases_from: None,
        ended: None,
    }
}

/// What to watch: task completion or why it cannot be compared, errors,
/// the server routes and the goals that name the feature (a former key
/// counts).
#[test]
fn what_to_watch_names_the_verdicts_measures_and_the_goals() {
    let m = map();
    let export = &m.features[0];
    let goals = goals_of(
        export,
        &[
            goal("success:pdf"),
            goal("not_great:export"),
            goal("success:search"),
            goal("error_rate"),
        ],
    );
    let kpis: Vec<&str> = goals.iter().map(|g| g.kpi.as_str()).collect();
    assert_eq!(kpis, ["success:pdf", "not_great:export"]);
    let w = watch(export, None, &goals);
    assert!(
        w[0].starts_with("Task completion: no session started"),
        "{w:?}"
    );
    assert!(w.iter().any(|x| x.contains("`POST /api/export`")), "{w:?}");
    assert!(
        w.iter()
            .any(|x| x == "Goal: Success rate of pdf to 80% by 2027-03-01."),
        "{w:?}"
    );
    let search = &m.features[1];
    let w = watch(search, None, &[]);
    assert!(w[0].starts_with("No success event"), "{w:?}");
    assert_eq!(w.len(), 1, "{w:?}");
}
