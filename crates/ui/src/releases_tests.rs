//! The Releases page and its lines (#1368). The tests of the table it
//! replaces are here, on the opened line.

use super::*;
use crate::release_verdict::finding;
use openlens_engine::deploys::Status;
use openlens_engine::releases::Release;

/// The page of `list`, its releases compared with nothing.
fn page(p: &ProjectInfo<'_>, list: &Releases) -> String {
    view(p, list, false)
}

fn view(p: &ProjectInfo<'_>, list: &Releases, latest_late: bool) -> String {
    releases(
        p,
        &ReleasesView {
            list,
            latest_late,
            asked: None,
            environments: &[],
            environment: "production",
            top: TopRelease::Unread,
            notes: Some(&[]),
            waiting: None,
            names: &BTreeMap::new(),
            delivery: None,
        },
    )
    .into_string()
}

/// D-481: the line of the newest release says that its measures are for
/// later, and only that line.
#[test]
fn the_newest_release_says_that_its_measures_are_being_read() {
    let p = ProjectInfo {
        id: "demo",
        name: "Demo",
        key: "k",
    };
    let of = |name: &str| Release {
        release: name.into(),
        environment: "production".into(),
        state: State::Live,
        share: 1.0,
        first_seen: "2026-11-20 10:00".into(),
        last_seen: "2026-11-21 10:00".into(),
        users: 8,
        users_change: None,
        all_visitors: 12,
        events: 8,
        staging_secs: None,
        staged_as: None,
        deployed_at: None,
        deploy: None,
        finding: None,
        runtime: None,
        changes: None,
    };
    let list = Releases {
        audience: None,
        days: 90,
        timezone: "UTC".into(),
        measure: "",
        releases: vec![of("v2"), of("v1")],
        deploys: Vec::new(),
        deploy_hook: None,
        notes: Default::default(),
        armed: Vec::new(),
        changes_left_out: 0,
        latest: None,
        read_from: None,
        kept_per_day: None,
        daily: Default::default(),
    };
    let said = "Its measures and routes are being read";
    let html = view(&p, &list, true);
    assert!(line_of(&html, "v2").contains(said), "{html}");
    assert_eq!(html.matches(said).count(), 1, "{html}");
    assert!(!page(&p, &list).contains(said));
}

/// The line of the release `name`, open.
fn line_of(html: &str, name: &str) -> String {
    let list = html.split("How releases are compared").next();
    list.unwrap_or_default()
        .split(r#"<details class="lline""#)
        .find(|l| l.contains(&format!(r#"<strong class="rl-name">{name}</strong>"#)))
        .unwrap_or_default()
        .to_owned()
}

/// `html` without the scripts of the palette and of the dialogs.
fn without_scripts(html: &str) -> String {
    crate::palette_script::without_palette(html).replace(crate::dialog_tag(), "")
}

#[test]
fn each_release_links_to_the_board_filtered_on_it() {
    let p = ProjectInfo {
        id: "demo",
        name: "Demo",
        key: "k",
    };
    let row = Release {
        release: "v2 <b>".into(),
        environment: "production".into(),
        state: State::RolledBack,
        share: 0.1,
        first_seen: "2026-11-20 10:00".into(),
        last_seen: "2026-11-21 10:00".into(),
        users: 8,
        users_change: None,
        all_visitors: 12,
        events: 8,
        staging_secs: Some(90_000),
        staged_as: Some("2026-11-19.1".into()),
        deployed_at: Some("2026-11-20 09:58".into()),
        deploy: Some(Status::Succeeded),
        finding: Some(finding("v2", "regressed", "New error: TypeError <x>")),
        runtime: None,
        changes: None,
    };
    let failed = Release {
        release: "v3".into(),
        state: State::Failed,
        users: 0,
        users_change: None,
        all_visitors: 0,
        events: 0,
        deployed_at: None,
        deploy: Some(Status::Failed),
        ..row.clone()
    };
    // The same name in staging: the link to it still has one target.
    let staged = Release {
        environment: "staging".into(),
        ..row.clone()
    };
    let r = Releases {
        audience: None,
        days: 90,
        timezone: "UTC".into(),
        measure: "distinct visitors per day, logged in or not",
        releases: vec![row, staged, failed],
        deploys: Vec::new(),
        deploy_hook: None,
        notes: Default::default(),
        armed: Vec::new(),
        changes_left_out: 0,
        latest: None,
        read_from: Some("2026-11-02".into()),
        kept_per_day: Some(100),
        daily: Default::default(),
    };
    let html = page(&p, &r);
    // Without the delivery, the page says so.
    let delivery = ">Delivery</h3><p class=\"muted\">Could not be read now";
    assert!(html.contains(delivery), "{html}");
    assert!(html.contains("The days before 2026-11-02 were not read"));
    assert!(html.contains("rest on 100 releases a day at most"));
    assert!(
        html.contains("/p/demo?env=production&amp;release=v2%20%3Cb%3E"),
        "{html}"
    );
    let id = r#"id="release-v2 &lt;b&gt;""#;
    assert_eq!(html.matches(id).count(), 1, "{html}");
    assert!(html.contains("Rolled back"));
    assert!(html.contains("1 d 1 h"));
    assert!(!html.contains("v2 <b>"), "escaped");
    assert!(html.contains("2026-11-20 09:58"), "the deploy time");
    assert!(
        !html.contains("release=v3"),
        "no board link for a deploy with no traffic"
    );
    // What makes a release is on the Install page (#1369).
    let install = r#"href="/p/demo/settings/install#deploy-hook""#;
    assert!(html.contains(install) && !html.contains("Make the URL"));
    assert!(html.contains("regressed"), "the finding");
    assert!(html.contains("TypeError &lt;x&gt;"), "its reason, escaped");
}

#[test]
fn a_regressed_release_is_marked_beyond_colour_and_compared_with_the_one_before() {
    let p = ProjectInfo {
        id: "demo",
        name: "Demo",
        key: "k",
    };
    let old = Release {
        release: "v1".into(),
        environment: "production".into(),
        state: State::Superseded,
        share: 0.0,
        first_seen: "2026-11-10 10:00".into(),
        last_seen: "2026-11-20 10:00".into(),
        users: 10,
        users_change: None,
        all_visitors: 15,
        events: 50,
        staging_secs: None,
        staged_as: None,
        deployed_at: None,
        deploy: None,
        finding: None,
        runtime: None,
        changes: None,
    };
    let new = Release {
        release: "v2".into(),
        state: State::Live,
        share: 1.0,
        users: 20,
        finding: Some(finding("v2", "regressed", "Bounce went up")),
        ..old.clone()
    };
    let r = Releases {
        audience: None,
        days: 90,
        timezone: "UTC".into(),
        measure: "distinct visitors per day, logged in or not",
        releases: vec![new.clone(), old.clone()],
        deploys: Vec::new(),
        deploy_hook: None,
        notes: Default::default(),
        armed: Vec::new(),
        changes_left_out: 0,
        latest: None,
        read_from: Some("2026-11-02".into()),
        kept_per_day: None,
        daily: Default::default(),
    };
    let html = page(&p, &r);
    let (v2, v1) = (line_of(&html, "v2"), line_of(&html, "v1"));
    // Without colour, the finding still shows: an icon and the word.
    let regressed = crate::release_verdict::conclusion_tag("regressed").into_string();
    assert!(v2.contains(&regressed), "{v2}");
    assert!(regressed.contains("<svg") && regressed.contains("regressed"));
    assert!(v2.contains("by claude"), "its author: {v2}");
    assert!(
        !v1.contains(&regressed) && v1.contains("Not analysed yet"),
        "{v1}"
    );
    // The newer release is compared with the one before in its
    // environment; the oldest has nothing to compare with.
    assert!(
        v2.contains("class=\"delta ") && v2.contains(" vs v1"),
        "{v2}"
    );
    assert!(!v1.contains("class=\"delta "), "{v1}");
    // Averages of days: the change made before they were rounded.
    let averages = Releases {
        releases: vec![
            Release {
                users_change: Some(-0.42),
                ..new
            },
            old,
        ],
        ..r
    };
    let averages = page(&p, &averages);
    assert!(averages.contains("−42%") && html.contains("+100%"));
    assert!(!html.contains("style=") && !without_scripts(&html).contains("<script"));
}

#[test]
fn without_runtime_stats_no_runtime_line_and_one_explanation_on_the_release_page_only() {
    use openlens_engine::runtime::RuntimeShown;
    use openlens_engine::verdict_backend::LatestCompared;
    let p = ProjectInfo {
        id: "demo",
        name: "Demo",
        key: "k",
    };
    let old = Release {
        release: "v1".into(),
        environment: "production".into(),
        state: State::Superseded,
        share: 0.0,
        first_seen: "2026-11-10 10:00".into(),
        last_seen: "2026-11-20 10:00".into(),
        users: 10,
        users_change: None,
        all_visitors: 15,
        events: 50,
        staging_secs: None,
        staged_as: None,
        deployed_at: None,
        deploy: None,
        finding: None,
        runtime: None,
        changes: None,
    };
    let rt = RuntimeShown {
        restarts: 210,
        restarts_per_day: Some(70.0),
        previous_restarts_per_day: Some(0.5),
        rss_max_bytes: Some(300 << 20),
        previous_rss_max_bytes: Some(200 << 20),
        rss_growth: Some(0.5),
        loop_delay_p99_ms: Some(40.0),
        previous_loop_delay_p99_ms: Some(20.0),
    };
    let new = Release {
        release: "v2".into(),
        state: State::Live,
        runtime: Some(rt.clone()),
        ..old.clone()
    };
    let shown = |runtime: Option<RuntimeShown>| {
        let r = Releases {
            audience: None,
            days: 90,
            timezone: "UTC".into(),
            measure: "distinct visitors per day, logged in or not",
            releases: vec![new.clone(), old.clone()],
            deploys: Vec::new(),
            deploy_hook: None,
            notes: Default::default(),
            armed: Vec::new(),
            changes_left_out: 0,
            read_from: None,
            kept_per_day: None,
            daily: Default::default(),
            latest: Some(LatestCompared {
                release: "v2".into(),
                environment: "production".into(),
                previous_release: Some("v1".into()),
                finding: None,
                layers: Vec::new(),
                backend: false,
                routes: Vec::new(),
                runtime,
                note: None,
            }),
        };
        page(&p, &r)
    };
    // A runtime line for the release with stats, none for the other, and
    // never the explanation on a line that is not the newest.
    let html = shown(None);
    assert!(line_of(&html, "v2").contains("RSS 300"), "{html}");
    let v1 = line_of(&html, "v1");
    assert!(!v1.is_empty() && !v1.contains("Runtime"), "{v1}");
    assert!(!v1.contains("captureRuntime"), "{v1}");
    // Its comparison: one line says how to get them, and no numbers.
    let card = &html[html.find("ver-h").unwrap_or(0)..];
    assert_eq!(card.matches("captureRuntime()").count(), 1, "{card}");
    assert!(!card.contains("Largest RSS"), "{card}");
    // With stats: the line, each number next to v1, no explanation.
    let html = shown(Some(rt));
    let card = &html[html.find("ver-h").unwrap_or(0)..];
    assert!(
        card.contains("Largest RSS") && card.contains("on v1"),
        "{card}"
    );
    assert!(!card.contains("captureRuntime"), "{card}");
    assert!(!html.contains("style=") && !without_scripts(&html).contains("<script"));
}

/// A state in the words of the page, the days it ran, and its counts. The
/// API keeps `superseded`.
#[test]
fn a_line_says_the_state_the_days_and_the_counts_in_words() {
    use openlens_engine::release_changes::{ReleaseChanges, State as Counted};
    let p = ProjectInfo {
        id: "demo",
        name: "Demo",
        key: "k",
    };
    let counts = |state: Counted, n: Option<usize>| {
        Some(ReleaseChanges {
            state,
            with: Some("v0".into()),
            better: n,
            worse: n.map(|_| 0),
            compared_at: None,
        })
    };
    let one = |name: &str, state: State, changes: Option<ReleaseChanges>| Release {
        release: name.into(),
        environment: "production".into(),
        state,
        share: 0.2,
        first_seen: "2025-12-08 10:00".into(),
        last_seen: "2025-12-17 10:00".into(),
        users: 10,
        users_change: None,
        all_visitors: 15,
        events: 50,
        staging_secs: None,
        staged_as: None,
        deployed_at: None,
        deploy: None,
        finding: None,
        runtime: None,
        changes,
    };
    let list = Releases {
        audience: None,
        days: 90,
        timezone: "UTC".into(),
        measure: "distinct visitors per day, logged in or not",
        releases: vec![
            one(
                "v3",
                State::RollingOut,
                counts(Counted::NotComparedYet, None),
            ),
            one("v2", State::Live, counts(Counted::Compared, Some(3))),
            one(
                "v1",
                State::Superseded,
                counts(Counted::NoReleaseBefore, None),
            ),
        ],
        deploys: Vec::new(),
        deploy_hook: None,
        notes: Default::default(),
        armed: Vec::new(),
        changes_left_out: 0,
        latest: None,
        read_from: None,
        kept_per_day: None,
        daily: Default::default(),
    };
    let html = page(&p, &list);
    assert!(
        html.contains("v2 is live, v3 reaches 20% of people"),
        "{html}"
    );
    let (v3, v2, v1) = (
        line_of(&html, "v3"),
        line_of(&html, "v2"),
        line_of(&html, "v1"),
    );
    assert!(v3.contains("Rolling out to 20% of people"), "{v3}");
    assert!(
        v3.contains("Not compared yet") && !v3.contains(" better"),
        "{v3}"
    );
    assert!(v2.contains("Since 8 December 2025"), "{v2}");
    assert!(v2.contains("3 better") && v2.contains("0 worse"), "{v2}");
    assert!(
        v1.contains(">Replaced<") && v1.contains("8 to 17 December 2025"),
        "{v1}"
    );
    assert!(!html.to_lowercase().contains("superseded"), "{html}");
}
