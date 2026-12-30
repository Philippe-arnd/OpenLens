//! The list of flags: what each changes, in words, and its switch.
#![allow(clippy::unwrap_used)]

use super::*;
use openlens_meta::FlagDates;

fn listed(json: serde_json::Value, kept: FlagDates) -> Listed {
    let mut f = serde_json::json!({"key": "new", "enabled": true, "rollout": 50});
    for (k, v) in json.as_object().unwrap() {
        f[k] = v.clone();
    }
    Listed::new(serde_json::from_value(f).unwrap(), kept)
}

fn effect_of(finished: Option<(f64, f64, f64)>, why_none: Option<NoEffect>) -> Effect {
    Effect {
        flag: "new".into(),
        enabled: true,
        rollout: 50,
        variants: 0,
        random_split: true,
        with: None,
        without: None,
        finished: finished.map(|(by, low, high)| Difference { by, low, high }),
        errors: None,
        why_none,
    }
}

fn page(x: &Listed, effects: FlagEffects<'_>, may_change: bool) -> String {
    let p = ProjectInfo {
        id: "app",
        name: "App",
        key: "k",
    };
    let view = FlagsView {
        flags: std::slice::from_ref(x),
        effects,
        may_change,
        tz: "UTC",
    };
    flags(&p, &view).into_string()
}

fn with(x: &Listed, e: Effect) -> String {
    let all = Effects {
        days: 30,
        environment: "production".into(),
        compares: "sessions",
        sessions: 100,
        flags: vec![e],
    };
    page(x, FlagEffects::Read(&all), true)
}

fn plain() -> Listed {
    listed(serde_json::json!({}), FlagDates::default())
}

#[test]
fn an_effect_has_a_direction_only_when_its_range_leaves_out_zero() {
    let said = |d| with(&plain(), effect_of(Some(d), None));
    let up = said((0.08, 0.03, 0.13));
    assert!(
        up.contains("+8 points finished") && up.contains("tone-better"),
        "{up}"
    );
    let down = said((-0.08, -0.13, -0.03));
    assert!(down.contains("\u{2212}8 points finished"), "{down}");
    let close = said((0.08, -0.01, 0.17));
    assert!(close.contains("Too close to call") && !close.contains("8 points"));
}

#[test]
fn a_flag_without_an_effect_says_why() {
    let never = FlagDates {
        first_on: Some(0),
        ..FlagDates::default()
    };
    let off = serde_json::json!({"enabled": false});
    let why = |x: &Listed, w| with(x, effect_of(None, Some(w)));
    let on = plain();
    assert!(why(&on, NoEffect::NobodyWithout).contains("Nobody without it yet"));
    assert!(why(&listed(off.clone(), never), NoEffect::NobodyWith).contains("Never on"));
    // Not stored: it is not known.
    let unknown = listed(off, FlagDates::default());
    let html = why(&unknown, NoEffect::NobodyWith);
    assert!(!html.contains("Never on") && html.contains("Nobody with it"));
    assert!(why(&on, NoEffect::Unread).contains("Not read"));
}

#[test]
fn a_flag_that_names_people_says_it_is_not_a_random_split() {
    let mut e = effect_of(Some((0.08, 0.03, 0.13)), None);
    assert!(!with(&plain(), e.clone()).contains("Not a random split"));
    e.random_split = false;
    assert!(with(&plain(), e).contains("Not a random split"));
}

#[test]
fn the_list_and_its_switches_do_not_wait_for_the_effects() {
    let x = plain();
    for (effects, word) in [
        (FlagEffects::Comparing, "Being compared"),
        (FlagEffects::Unread, "Not read"),
    ] {
        let html = page(&x, effects, true);
        assert!(html.contains(word) && html.contains("aria-label=\"Flag new\""));
        assert!(html.contains(&format!("name=\"seen\" value=\"{}\"", x.mark)));
        assert!(!page(&x, effects, false).contains("role=\"switch\""));
    }
    // The whole page takes the place of the first list, whose ids must not
    // be there twice.
    let first = page(&x, FlagEffects::Comparing, true);
    assert!(first.contains("<div class=\"list-waiting\">"));
    assert!(!first.contains("id=\"flags-list\"") && !first.contains("id=\"page-about\""));
    assert!(crate::CSS.contains(".list-waiting:not(:last-child) { display: none; }"));
}

#[test]
fn the_flag_everyone_has_is_named_with_its_day() {
    let since = chrono::DateTime::parse_from_rfc3339("2024-12-08T10:00:00Z").unwrap();
    let kept = FlagDates {
        everyone: Some(since.timestamp()),
        ..FlagDates::default()
    };
    let x = listed(serde_json::json!({"rollout": 100}), kept);
    let html = page(&x, FlagEffects::Unread, true);
    assert!(
        html.contains("has reached everyone since 8 December 2024."),
        "{html}"
    );
    assert!(!page(&plain(), FlagEffects::Unread, true).contains("has reached everyone"));
}

#[test]
fn a_reader_finds_on_the_page_of_a_flag_who_gets_it() {
    let x = listed(
        serde_json::json!({"roles": ["admin"], "accounts": ["acme", "globex"],
            "rules": [{"property": "plan", "op": "in", "values": ["pro"]}]}),
        FlagDates::default(),
    );
    let p = ProjectInfo {
        id: "app",
        name: "App",
        key: "k",
    };
    let html = flag_edit(&p, Some(&x.flag), None, &[], None, false).into_string();
    for said in ["50%", "admin", "2 accounts", "plan"] {
        assert!(html.contains(said), "{said}: {html}");
    }
    assert!(!html.contains("<form class=\"settings\""));
}
