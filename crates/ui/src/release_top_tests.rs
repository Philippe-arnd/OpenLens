use super::*;
use std::collections::BTreeMap;

use openlens_engine::audience::Audience;
use openlens_engine::releases::{Release, Releases, State};
use openlens_engine::verdict::{Baseline, NewError, Side, UsedFeature, compare};

/// 1,000 sessions, `errors` of them with an error, and 400 people, `used`
/// of them on `export`.
fn side(release: &str, errors: i64, used: i64) -> Side {
    Side {
        release: release.into(),
        users: 400,
        sessions: 1_000,
        error_sessions: errors,
        used: vec![UsedFeature {
            feature: "export".into(),
            users: used,
            sessions: 400,
            error_sessions: 10,
        }],
        ..Side::default()
    }
}

fn report(now: &Side, before: Option<&Side>) -> Report {
    Report {
        baseline: before.map(|b| Baseline {
            from: "2025-12-08 09:00".into(),
            to: "2025-12-17 09:00".into(),
            days: 9,
            sessions: 1_000,
            release: Some(b.release.clone()),
        }),
        ..compare(Audience::Normal, "production", now, before, 200, &[])
    }
}

fn shown(top: TopRelease<'_>, notes: &[(String, String)]) -> String {
    with_notes(top, Some(notes))
}

fn with_notes(top: TopRelease<'_>, notes: Option<&[(String, String)]>) -> String {
    let names = BTreeMap::from([("export".to_owned(), "Export <all>".to_owned())]);
    let waiting = BTreeMap::from([("v2".to_owned(), 2)]);
    let list = Releases {
        audience: None,
        days: 90,
        timezone: "UTC".into(),
        measure: "",
        releases: vec![Release {
            release: "v2".into(),
            environment: "production".into(),
            state: State::Live,
            share: 1.0,
            first_seen: "2025-12-18 10:00".into(),
            last_seen: "2025-12-28 10:00".into(),
            users: 400,
            users_change: None,
            all_visitors: 400,
            events: 5_000,
            staging_secs: None,
            staged_as: None,
            deployed_at: None,
            deploy: None,
            finding: None,
            runtime: None,
            changes: None,
        }],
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
    card(
        "p1",
        &ReleasesView {
            list: &list,
            latest_late: false,
            asked: None,
            environments: &[],
            environment: "production",
            top,
            notes,
            waiting: Some(&waiting),
            names: &names,
            delivery: None,
        },
    )
    .into_string()
}

#[test]
fn a_clear_change_is_better_or_worse_and_the_others_are_one_click_away() {
    let (now, before) = (side("v2", 20, 100), side("v1", 200, 300));
    let r = report(&now, Some(&before));
    let html = shown(TopRelease::Compared(&r), &[]);
    let (better, worse) = html.split_once("Worse</h3>").unwrap_or_default();
    assert!(html.contains("v2 against v1"), "{html}");
    assert!(
        better.contains("Sessions with errors") && better.contains("20% to"),
        "{better}"
    );
    assert!(
        better.contains("/p/p1/errors?env=production&amp;release=v2"),
        "{better}"
    );
    // By its name in the map, escaped, and by its page.
    assert!(worse.contains("Export &lt;all&gt;, used by"), "{worse}");
    assert!(worse.contains("/p/p1/features/export?"), "{worse}");
    assert!(worse.contains("no clear change"), "{worse}");
    assert!(
        html.contains("18 to 28 December 2025, against 8 to 17 December 2025"),
        "{html}"
    );
    assert!(html.contains("Not analysed yet"), "{html}");
    assert!(html.contains("2 recommendations about v2"), "{html}");
}

/// Nothing clear says so and never that all is well; a new error is still
/// named.
#[test]
fn nothing_clear_is_said_and_never_that_all_is_well() {
    let (mut now, before) = (side("v2", 50, 200), side("v1", 50, 200));
    now.new_errors = vec![NewError {
        fingerprint: "f".into(),
        sample: "TypeError: <x>".into(),
        users: 4,
        count: 9,
        server: false,
    }];
    let r = report(&now, Some(&before));
    let html = shown(TopRelease::Compared(&r), &[]);
    assert!(html.contains("<strong>No clear change</strong>"), "{html}");
    assert!(
        html.contains("1 new error<") && html.contains("New error: TypeError: &lt;x&gt;"),
        "{html}"
    );
    for word in [
        "all is well",
        "All is well",
        "healthy",
        "quieter",
        ">Better<",
        ">Worse<",
    ] {
        assert!(!html.contains(word), "{word}: {html}");
    }
}

#[test]
fn a_comparison_that_cannot_be_shown_says_why() {
    let refused = shown(TopRelease::Refused("No release <v9> with traffic."), &[]);
    assert!(
        refused.contains("No release &lt;v9&gt; with traffic."),
        "{refused}"
    );
    assert!(
        refused.contains("/p/p1/releases?env=production"),
        "{refused}"
    );
    assert!(shown(TopRelease::Unread, &[]).contains("could not be read right now"));
    let waits = shown(TopRelease::BeingCompared, &[]);
    assert!(
        waits.contains("being compared. Reload the page") && !waits.contains("could not be read"),
        "{waits}"
    );
    assert!(shown(TopRelease::Nothing, &[]).contains("nothing to compare"));
    let first = report(&side("v1", 5, 5), None);
    let first = shown(TopRelease::Compared(&first), &[]);
    assert!(first.contains("Nothing came before it"), "{first}");
}

#[test]
fn the_notes_of_the_two_periods_are_under_the_dates() {
    let r = report(&side("v2", 5, 5), Some(&side("v1", 5, 5)));
    let note = |day: &str, text: &str| (day.to_owned(), text.to_owned());
    let notes = [
        note("2025-12-10", "Newsletter <sent>"),
        note("2025-12-11", "b"),
        note("2025-12-12", "c"),
        note("2025-12-13", "d"),
    ];
    let html = shown(TopRelease::Compared(&r), &notes);
    assert!(
        html.contains("Note, 10 December 2025: Newsletter &lt;sent&gt;"),
        "{html}"
    );
    assert!(html.contains("1 more on the timeline"), "{html}");
    let said = "The notes of these days could not be read now";
    assert!(!html.contains(said), "{html}");
    let html = with_notes(TopRelease::Compared(&r), None);
    assert!(html.contains(said), "{html}");
}
