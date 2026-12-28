use super::*;
use crate::commands::setup::ProjectStep;

fn st(key: &'static str, by: By, done: bool) -> ProjectStep {
    ProjectStep {
        key,
        label: key,
        by,
        required: true,
        done,
        detail: None,
        how: None,
    }
}

fn setup(agent_done: bool, human_done: bool) -> ProjectSetup {
    let steps = vec![
        st("events", By::Agent, true),
        st("app_url", By::Human, human_done),
        st("map", By::Agent, agent_done),
    ];
    let done = steps.iter().filter(|s| s.done).count();
    ProjectSetup {
        id: "shop".into(),
        name: "Shop".into(),
        total: steps.len(),
        done,
        steps,
        watch_url: "/p/shop/setup".into(),
        map_coverage: None,
        map_warnings: None,
    }
}

const NOW: i64 = 1_800_000_000;

fn signals(s: &ProjectSetup, note_age: Option<i64>, write_age: Option<i64>) -> Signals<'_> {
    Signals {
        s,
        now: NOW,
        last_note: note_age.map(|a| (NOW - a * 60, "adding identify()".to_owned())),
        last_write: write_age.map(|a| NOW - a * 60),
        token_used: None,
        pending: 0,
        entries: Vec::new(),
    }
}

/// A status line is one line of plain text: an HTML note is kept as
/// text (the page escapes it), a 500-character one is refused.
#[test]
fn a_note_is_one_short_line() {
    assert_eq!(
        note_text("  adding\nidentify()\tto <b>auth</b> ").ok(),
        Some("adding identify() to <b>auth</b>".to_owned())
    );
    assert!(note_text(&"x".repeat(500)).is_err());
    assert!(note_text(" \n ").is_err());
    assert!(note_text(&"é".repeat(NOTE_MAX)).is_ok());
}

/// The sentence comes from the action's name; the detail an agent could
/// have chosen (a flag key, a title) never shows.
#[test]
fn sentences_never_carry_the_raw_detail() {
    assert_eq!(
        sentence("feature_map.save", "version 3 (api)"),
        "Pushed the feature map, version 3"
    );
    assert_eq!(
        sentence("feature_map.save", "version <script>"),
        "Pushed the feature map"
    );
    for (action, detail) in [
        ("flag.save", "<img src=x>"),
        ("action.propose", "Secret title"),
        ("person.forget", "user-42"),
    ] {
        assert!(!sentence(action, detail).contains(detail));
    }
}

/// A note shows under *Now* while under 15 minutes old; silence then
/// ends the working state, and after 30 minutes the agent counts as
/// stopped and the page stops refreshing.
#[test]
fn the_now_line_follows_the_agent() {
    let s = setup(false, true);
    let working = now_line(signals(&s, Some(2), None));
    assert_eq!(working.now.state, NowState::Working);
    assert_eq!(working.now.note.as_deref(), Some("adding identify()"));
    assert!(working.refresh);
    let quiet = now_line(signals(&s, Some(20), None));
    assert!(quiet.now.note.is_none() && quiet.now.state == NowState::Quiet && quiet.refresh);
    let idle = now_line(signals(&s, Some(45), None));
    assert_eq!(idle.now.state, NowState::Idle);
    assert_eq!(idle.now.agent_step, Some("map"));
    assert!(!idle.refresh);
    // Not started yet: the page waits for the agent's first step.
    let never = now_line(signals(&s, None, None));
    assert!(never.now.state == NowState::Idle && never.now.minutes.is_none() && never.refresh);
    // An agent's write counts as a sign of life too.
    assert!(now_line(signals(&s, None, Some(1))).active);
}

/// Once the agent's steps are done, what is left is the person's; once
/// every step is done, the page stops refreshing.
#[test]
fn what_waits_for_the_person_then_done() {
    let s = setup(true, false);
    let waiting = now_line(signals(&s, Some(40), None));
    assert_eq!(waiting.now.state, NowState::Waiting);
    assert!(
        waiting
            .now
            .for_you
            .iter()
            .any(|f| f.href.ends_with("#step-app_url"))
    );
    assert!(!waiting.refresh);
    let wired = setup(true, true);
    let done = now_line(signals(&wired, Some(1), None));
    assert_eq!(done.now.state, NowState::Done);
    assert!(!done.refresh);
}
