#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]

use serde_json::{Value, json};

use super::*;

const LINK: &str = "/p/app/replays/s1";

/// A page with a few elements: two buttons, a link, a plain block, an
/// email field and some (masked) text.
fn snapshot(t: i64) -> Value {
    let el = |id: i64, tag: &str, attrs: Value, kids: Vec<Value>| json!({"type": 2, "id": id, "tagName": tag, "attributes": attrs, "childNodes": kids});
    let text = |id: i64, s: &str| json!({"type": 3, "id": id, "textContent": s});
    let body = el(
        3,
        "body",
        json!({}),
        vec![
            el(
                10,
                "button",
                json!({"id": "save"}),
                vec![text(11, "Jane Secret")],
            ),
            el(12, "button", json!({"id": "broken"}), vec![]),
            el(13, "a", json!({"href": "/help", "id": "help"}), vec![]),
            el(14, "div", json!({"class": "card"}), vec![]),
            el(
                15,
                "input",
                json!({"name": "email", "value": "hunter2", "placeholder": "Private note"}),
                vec![],
            ),
        ],
    );
    json!({"type": 2, "timestamp": t, "data": {"node": {"type": 0, "id": 1, "childNodes": [
        el(2, "html", json!({}), vec![body])
    ]}, "initialOffset": {"left": 0, "top": 0}}})
}

fn meta(t: i64) -> Value {
    json!({"type": 4, "timestamp": t, "data": {"href": "https://app.test/notes", "width": 1280, "height": 800}})
}

fn click(t: i64, id: i64) -> Value {
    json!({"type": 3, "timestamp": t, "data": {"source": 2, "type": 2, "id": id, "x": 10, "y": 10}})
}

fn mutation(t: i64) -> Value {
    json!({"type": 3, "timestamp": t, "data": {"source": 0, "texts": [{"id": 11, "value": "Leaked words"}],
        "attributes": [], "removes": [], "adds": []}})
}

fn mouse_move(t: i64) -> Value {
    json!({"type": 3, "timestamp": t, "data": {"source": 1, "positions": [{"x": 1, "y": 2, "id": 3, "timeOffset": 0}]}})
}

fn typed(t: i64, id: i64, masked: &str) -> Value {
    json!({"type": 3, "timestamp": t, "data": {"source": 5, "id": id, "text": masked, "isChecked": false, "userTriggered": true}})
}

fn recording(events: Vec<Value>) -> Recording {
    parse(&Value::Array(events).to_string())
}

fn tracked(event: &str, ms: i64, path: &str) -> Tracked {
    Tracked {
        event: event.into(),
        ms,
        path: Some(path.into()),
        ..Tracked::default()
    }
}

fn clicked(ms: i64, label: &str, rage: bool) -> Tracked {
    Tracked {
        label: Some(label.into()),
        rage,
        ..tracked("$click", ms, "/notes")
    }
}

fn of(b: &Built, kind: Kind) -> Vec<&Moment> {
    b.moments.iter().filter(|m| m.kind == kind).collect()
}

#[test]
fn a_click_nothing_answers_is_dead_and_a_click_the_page_answers_is_not() {
    let rec = recording(vec![
        meta(0),
        snapshot(10),
        // The save button changes the page; the broken one does not.
        click(1_000, 11),
        mutation(1_300),
        click(5_000, 12),
        // A click on a plain block is not a missed action.
        click(7_000, 14),
        mouse_move(9_000),
    ]);
    let b = build(&rec, &[], None, None, LINK);
    let dead = of(&b, Kind::DeadClick);
    assert_eq!(dead.len(), 1, "{:?}", b.moments);
    let label = dead[0].label.as_deref().unwrap_or_default();
    assert!(label.contains("broken"), "{label}");
    assert!(dead[0].ms > 1_300, "the answered click is not the dead one");

    // The same broken click, answered by a new page: no longer dead.
    let rec = recording(vec![meta(0), snapshot(10), click(5_000, 12), meta(5_400)]);
    assert!(of(&build(&rec, &[], None, None, LINK), Kind::DeadClick).is_empty());
}

#[test]
fn a_dead_click_takes_the_label_the_sdk_sent_never_recorded_text() {
    let rec = recording(vec![
        meta(0),
        snapshot(10),
        click(2_000, 11),
        mouse_move(4_000),
    ]);
    let events = [clicked(2_050, "Save", false)];
    let b = build(&rec, &events, None, None, LINK);
    let dead = of(&b, Kind::DeadClick);
    assert_eq!(dead.len(), 1, "{:?}", b.moments);
    assert_eq!(dead[0].label.as_deref(), Some("Save"));
    assert!(of(&b, Kind::Click).is_empty(), "one moment, not two");
}

#[test]
fn back_to_the_page_before_within_seconds_is_a_u_turn_and_later_is_not() {
    let fast = [
        tracked("$pageview", 0, "/a"),
        tracked("$pageview", 2_000, "/b"),
        tracked("$pageview", 2_000 + UTURN_MS / 2, "/a"),
    ];
    let b = build(&Recording::default(), &fast, None, None, LINK);
    let turns = of(&b, Kind::UTurn);
    assert_eq!(turns.len(), 1, "{:?}", b.moments);
    assert_eq!(turns[0].from.as_deref(), Some("/b"));
    assert_eq!(turns[0].page.as_deref(), Some("/a"));

    let slow = [
        tracked("$pageview", 0, "/a"),
        tracked("$pageview", 2_000, "/b"),
        tracked("$pageview", 2_000 + UTURN_MS * 3, "/a"),
    ];
    let b = build(&Recording::default(), &slow, None, None, LINK);
    assert!(of(&b, Kind::UTurn).is_empty());
    assert!(of(&b, Kind::Page).len() > turns.len());
}

#[test]
fn idle_counts_only_a_long_pause_followed_by_an_action() {
    let pause = IDLE_MS * 2;
    // Still, then a click.
    let rec = recording(vec![
        meta(0),
        snapshot(10),
        mouse_move(500),
        click(500 + pause, 10),
        mutation(500 + pause + 100),
    ]);
    let b = build(&rec, &[], None, None, LINK);
    let idle = of(&b, Kind::Idle);
    assert_eq!(idle.len(), 1, "{:?}", b.moments);
    assert!(idle[0].secs.unwrap_or(0) * 1000 >= IDLE_MS);

    // Moving all along: no idle.
    let mut busy = vec![meta(0), snapshot(10)];
    busy.extend((0..10).map(|i| mouse_move(500 + i * IDLE_MS / 4)));
    busy.push(click(500 + 10 * IDLE_MS / 4, 10));
    busy.push(mutation(600 + 10 * IDLE_MS / 4));
    assert!(of(&build(&recording(busy), &[], None, None, LINK), Kind::Idle).is_empty());

    // A long pause followed only by a mouse move: no action, no idle.
    let rec = recording(vec![
        meta(0),
        snapshot(10),
        mouse_move(500),
        mouse_move(500 + pause),
    ]);
    assert!(of(&build(&rec, &[], None, None, LINK), Kind::Idle).is_empty());
}

#[test]
fn rage_clicks_are_one_moment_counting_the_burst() {
    let events = [
        clicked(1_000, "Save", false),
        clicked(1_200, "Save", false),
        clicked(1_400, "Save", true),
        clicked(1_600, "Save", true),
        clicked(9_000, "Cancel", false),
    ];
    let b = build(&Recording::default(), &events, None, None, LINK);
    let rage = of(&b, Kind::Rage);
    assert_eq!(rage.len(), 1, "{:?}", b.moments);
    assert!(rage[0].count.unwrap_or(0) >= 3);
    assert_eq!(rage[0].label.as_deref(), Some("Save"));
    let clicks = of(&b, Kind::Click);
    assert!(clicks.iter().all(|c| c.label.as_deref() == Some("Cancel")));
}

#[test]
fn the_digest_is_cut_to_its_bounds_and_says_so() {
    // Many moments: more than the cap.
    let events: Vec<Tracked> = (0..(MAX_MOMENTS as i64 * 2))
        .map(|i| Tracked {
            message: Some("TypeError: x is undefined".into()),
            ..tracked("$error", i * 1_000, "/notes")
        })
        .collect();
    let b = build(&Recording::default(), &events, None, None, LINK);
    assert!(b.moments.len() <= MAX_MOMENTS);
    assert!(b.cut > 0);
    let from = b.next_from.unwrap();
    assert!(b.moments.iter().all(|m| m.ms / 1000 <= from));
    let total: usize = b.counts.values().sum();
    assert_eq!(total, b.moments.len() + b.cut);

    // #1061: the story and the tally are told before the cut, so an error
    // the cut leaves out of the list still reads in both, with the end.
    let mut events: Vec<Tracked> = (0..(MAX_MOMENTS as i64 * 2))
        .map(|i| clicked(i * 5_000, "Next", false))
        .collect();
    events.push(Tracked {
        message: Some("late".into()),
        ..tracked("$error", MAX_MOMENTS as i64 * 10_000 + 1_000, "/notes")
    });
    let b = build(&Recording::default(), &events, None, None, LINK);
    assert!(b.cut > 0 && b.moments.iter().all(|m| m.kind != Kind::Error));
    assert_eq!(b.tally.errors, 1);
    let words: String = b
        .story
        .iter()
        .map(|p| match p {
            story::Part::Text(s) | story::Part::Strong(s) | story::Part::Code(s) => s.as_str(),
        })
        .collect();
    assert!(
        words.contains("it an error") && words.contains("recording ends"),
        "{words}"
    );

    // Fat moments: the byte bound cuts before the count does.
    let long = "x".repeat(rrweb::MAX_NAME);
    let events: Vec<Tracked> = (0..(MAX_MOMENTS as i64))
        .map(|i| Tracked {
            feature: Some(format!("{long}{i}")),
            ..clicked(i * 5_000, &format!("{long}{i}"), false)
        })
        .collect();
    let link = format!(
        "https://analytics.example.com/p/app/replays/{}",
        "s".repeat(64)
    );
    let b = build(&Recording::default(), &events, None, None, &link);
    let bytes = serde_json::to_string(&b.moments).unwrap().len();
    assert!(bytes <= MAX_BYTES + 2, "{bytes}");
    assert!(b.cut > 0 && b.moments.len() < MAX_MOMENTS);

    // A window keeps only its stretch.
    let events: Vec<Tracked> = (0..20)
        .map(|i| tracked("$error", i * 1_000, "/a"))
        .collect();
    let b = build(&Recording::default(), &events, Some(5), Some(9), LINK);
    assert!(!b.moments.is_empty());
    assert!(b.moments.iter().all(|m| (5_000..10_000).contains(&m.ms)));
}

#[test]
fn recorded_text_and_values_never_appear_and_a_shortened_field_is_a_correction() {
    let rec = recording(vec![
        meta(0),
        snapshot(10),
        typed(1_000, 15, "*******"),
        typed(1_500, 15, "****"),
        mutation(1_600),
        click(3_000, 11),
        mutation(3_100),
    ]);
    let b = build(&rec, &[], None, None, LINK);
    let fixed = of(&b, Kind::Correction);
    assert_eq!(fixed.len(), 1, "{:?}", b.moments);
    assert_eq!(fixed[0].field.as_deref(), Some("email"));
    let out = serde_json::to_string(&b.moments).unwrap();
    for secret in ["Jane", "Secret", "hunter2", "Private", "Leaked", "***"] {
        assert!(!out.contains(secret), "{secret} in {out}");
    }

    // Typing on without deleting is only an input.
    let rec = recording(vec![
        meta(0),
        snapshot(10),
        typed(1_000, 15, "**"),
        typed(1_200, 15, "****"),
    ]);
    let b = build(&rec, &[], None, None, LINK);
    assert!(of(&b, Kind::Correction).is_empty());
    assert_eq!(of(&b, Kind::Input).len(), 1);
}

#[test]
fn every_moment_links_to_the_player_at_its_time_in_order() {
    let events = [
        tracked("$pageview", 100, "/notes"),
        clicked(2_000, "Save", false),
        Tracked {
            status: Some(0),
            method: Some("POST".into()),
            target: Some("/api/notes".into()),
            interrupted: true,
            ..tracked("$request_failed", 2_100, "/notes")
        },
    ];
    let rec = recording(vec![
        meta(0),
        snapshot(10),
        click(2_000, 10),
        mutation(2_050),
        mouse_move(6_000),
    ]);
    let b = build(&rec, &events, None, None, LINK);
    assert!(b.moments.windows(2).all(|w| w[0].ms <= w[1].ms));
    for m in &b.moments {
        assert!(
            m.link.starts_with(LINK) && m.link.ends_with(&format!("t={}", m.ms)),
            "{}",
            m.link
        );
    }
    assert_eq!(b.moments.last().map(|m| m.kind), Some(Kind::End));
    assert!(of(&b, Kind::FailedRequest).iter().all(|m| m.interrupted));
}

#[test]
fn hostile_recordings_read_as_little_as_they_can_without_failing() {
    assert_eq!(parse("not json").clicks.len(), 0);
    assert!(parse("{\"type\": 2}").unread > 0);
    // A page nested deeper than the reader goes: counted, its click kept.
    let mut node =
        json!({"type": 2, "id": 999, "tagName": "button", "attributes": {}, "childNodes": []});
    for i in 0..300 {
        node =
            json!({"type": 2, "id": i, "tagName": "div", "attributes": {}, "childNodes": [node]});
    }
    let deep = json!({"type": 2, "timestamp": 10, "data": {"node": node}});
    let rec = recording(vec![
        meta(0),
        deep,
        click(1_000, 999),
        json!({"type": 3}),
        json!(7),
    ]);
    assert!(rec.unread_pages > 0 && rec.unread > 0);
    assert_eq!(rec.clicks.len(), 1);
    assert!(
        build(&rec, &[], None, None, LINK)
            .moments
            .iter()
            .any(|m| m.kind == Kind::End)
    );
}

/// A confirmation dialog: two buttons with no id, inside a box inside a
/// `role=dialog`.
fn dialog(t: i64) -> Value {
    let el = |id: i64, tag: &str, attrs: Value, kids: Vec<Value>| json!({"type": 2, "id": id, "tagName": tag, "attributes": attrs, "childNodes": kids});
    let body = el(
        3,
        "body",
        json!({}),
        vec![el(
            20,
            "div",
            json!({"role": "dialog"}),
            vec![el(
                21,
                "div",
                json!({"class": "actions"}),
                vec![
                    el(22, "button", json!({}), vec![]),
                    el(23, "button", json!({}), vec![]),
                ],
            )],
        )],
    );
    json!({"type": 2, "timestamp": t, "data": {"node": {"type": 0, "id": 1, "childNodes": [
        el(2, "html", json!({}), vec![body])
    ]}, "initialOffset": {"left": 0, "top": 0}}})
}

/// #988: a click whose feature only comes from its page's route is named
/// by its element (its author label, else its tag and where it sits),
/// with the page's feature as context; a click whose element names a
/// feature keeps it as its label.
#[test]
fn a_click_without_data_feature_is_named_by_its_element_not_its_page_feature() {
    let rec = recording(vec![
        meta(0),
        dialog(10),
        click(2_000, 22),
        click(5_000, 23),
        click(8_000, 22),
        mouse_move(12_000),
    ]);
    let on_board = |ms: i64, label: Option<&str>| Tracked {
        label: label.map(Into::into),
        tag: Some("button".into()),
        feature: Some("board".into()),
        page_feature: true,
        ..tracked("$click", ms, "/app")
    };
    let tagged = Tracked {
        label: Some("save".into()),
        tag: Some("button".into()),
        feature: Some("save".into()),
        ..tracked("$click", 8_000, "/app")
    };
    let events = [
        on_board(2_000, None),
        on_board(5_000, Some("Delete task")),
        tagged,
    ];
    let b = build(&rec, &events, None, None, LINK);
    let dead = of(&b, Kind::DeadClick);
    assert_eq!(dead.len(), 3, "{:?}", b.moments);
    let bare = dead[0].label.as_deref().unwrap_or_default();
    assert!(bare.starts_with("button (no label) in dialog"), "{bare}");
    assert_eq!(dead[1].label.as_deref(), Some("Delete task"));
    for d in &dead[..2] {
        assert_eq!(d.feature.as_deref(), Some("board"));
        assert_eq!(d.feature_from, Some("page"));
        assert_ne!(d.label.as_deref(), Some("board"));
    }
    assert_eq!(dead[2].label.as_deref(), Some("save"));
    assert_eq!(dead[2].feature_from, None);
}

fn click_at(t: i64, id: i64, x: i64, y: i64) -> Value {
    json!({"type": 3, "timestamp": t, "data": {"source": 2, "type": 2, "id": id, "x": x, "y": y}})
}

/// rrweb's `DblClick`, fired after the 2nd click of a double-click.
fn dblclick(t: i64, id: i64, x: i64, y: i64) -> Value {
    json!({"type": 3, "timestamp": t, "data": {"source": 2, "type": 4, "id": id, "x": x, "y": y}})
}

/// A field value set at `t`, by the person or not (`None`: an older
/// recorder that did not say).
fn set(t: i64, id: i64, masked: &str, user: Option<bool>) -> Value {
    let mut data = json!({"source": 5, "id": id, "text": masked, "isChecked": false});
    if let Some(u) = user {
        data["userTriggered"] = json!(u);
    }
    json!({"type": 3, "timestamp": t, "data": data})
}

/// #998: a click that opens a modal whose fields the page fills on mount
/// is one click, not a dead click, and the page's values are not the
/// person's input.
#[test]
fn a_click_that_opens_a_prefilled_modal_is_one_click_and_no_field_change() {
    for user in [Some(false), None] {
        let rec = recording(vec![
            meta(0),
            snapshot(10),
            click(1_000, 10),
            // The modal's fields get their values in the click's own task.
            set(1_000, 15, "********", user),
            set(1_000, 15, "***", user),
            mouse_move(5_000),
        ]);
        let events = [clicked(1_000, "Open task", false)];
        let b = build(&rec, &events, None, None, LINK);
        assert_eq!(of(&b, Kind::Click).len(), 1, "{user:?} {:?}", b.moments);
        assert!(
            of(&b, Kind::DeadClick).is_empty(),
            "{user:?} {:?}",
            b.moments
        );
        if user == Some(false) {
            assert!(of(&b, Kind::Input).is_empty(), "{:?}", b.moments);
            assert!(of(&b, Kind::Correction).is_empty(), "{:?}", b.moments);
        }
    }
}

/// #998: a change stamped at the click's own ms answers it.
#[test]
fn a_change_at_the_very_ms_of_the_click_answers_it() {
    let rec = recording(vec![
        meta(0),
        snapshot(10),
        click(5_000, 12),
        mutation(5_000),
        mouse_move(9_000),
    ]);
    assert!(of(&build(&rec, &[], None, None, LINK), Kind::DeadClick).is_empty());
}

/// #998: a double-click whose 1st click opens a modal and whose 2nd lands
/// on a plain spot of it is one gesture, answered by the 1st click: no
/// dead click on the element that worked. A 2nd click elsewhere is still
/// judged on its own.
#[test]
fn a_double_click_is_one_gesture_answered_when_either_click_is() {
    let tracked_pair = [
        clicked(2_000, "task-details", false),
        clicked(2_200, "task-details", false),
    ];
    // Same spot; and another spot the recording marks a double-click.
    let same_spot = vec![
        meta(0),
        snapshot(10),
        click_at(2_000, 10, 300, 200),
        mutation(2_050),
        click_at(2_200, 14, 302, 201),
        mouse_move(6_000),
    ];
    let marked = vec![
        meta(0),
        snapshot(10),
        click_at(2_000, 10, 300, 200),
        mutation(2_050),
        click_at(2_200, 14, 600, 500),
        dblclick(2_200, 14, 600, 500),
        mouse_move(6_000),
    ];
    for events in [same_spot, marked] {
        let b = build(&recording(events), &tracked_pair, None, None, LINK);
        assert!(of(&b, Kind::DeadClick).is_empty(), "{:?}", b.moments);
        let clicks = of(&b, Kind::Click);
        assert_eq!(clicks.len(), 1, "{:?}", b.moments);
        assert!(clicks[0].count.unwrap_or(1) > 1);
    }

    // Far from the 1st click and not a double-click: its own click, dead.
    let rec = recording(vec![
        meta(0),
        snapshot(10),
        click_at(2_000, 10, 300, 200),
        mutation(2_050),
        click_at(2_200, 12, 600, 500),
        mouse_move(6_000),
    ]);
    assert_eq!(
        of(&build(&rec, &[], None, None, LINK), Kind::DeadClick).len(),
        1
    );
}

/// #998: repeated clicks merge into one moment that is rage only when the
/// SDK flagged one of them, whatever their count.
#[test]
fn repeated_clicks_are_rage_only_when_the_sdk_says_so() {
    let events = [
        clicked(1_000, "task-details", false),
        clicked(1_100, "task-details", false),
        clicked(1_600, "task-details", false),
        clicked(1_700, "task-details", false),
    ];
    let b = build(&Recording::default(), &events, None, None, LINK);
    assert!(of(&b, Kind::Rage).is_empty(), "{:?}", b.moments);
    let clicks = of(&b, Kind::Click);
    assert_eq!(clicks.len(), 1, "{:?}", b.moments);
    assert!(clicks[0].count.unwrap_or(0) >= 3);
}

/// A page with a new-task form tagged `data-feature`, as the SDK reports
/// it: a text field, a submit button and a label for the field; a label
/// wrapping a 2nd field; and things that are not fields: a label naming
/// no element, a label people click as a control and a checkbox.
fn form_page(t: i64) -> Value {
    let el = |id: i64, tag: &str, attrs: Value, kids: Vec<Value>| json!({"type": 2, "id": id, "tagName": tag, "attributes": attrs, "childNodes": kids});
    let form = el(
        20,
        "form",
        json!({"data-feature": "add-task"}),
        vec![
            el(
                23,
                "label",
                json!({"for": "title"}),
                vec![json!({"type": 3, "id": 24, "textContent": "Title"})],
            ),
            el(21, "input", json!({"id": "title", "type": "text"}), vec![]),
            el(22, "button", json!({"type": "submit"}), vec![]),
            el(
                27,
                "label",
                json!({}),
                vec![
                    json!({"type": 3, "id": 32, "textContent": "Due"}),
                    el(28, "input", json!({"type": "date"}), vec![]),
                ],
            ),
            el(25, "label", json!({"for": "nowhere"}), vec![]),
            el(
                26,
                "label",
                json!({"for": "title", "data-feature": "toggle"}),
                vec![],
            ),
            el(29, "input", json!({"type": "checkbox"}), vec![]),
        ],
    );
    json!({"type": 2, "timestamp": t, "data": {"node": {"type": 0, "id": 1, "childNodes": [
        el(2, "html", json!({}), vec![el(3, "body", json!({}), vec![form])])
    ]}, "initialOffset": {"left": 0, "top": 0}}})
}

fn focus(t: i64, id: i64) -> Value {
    json!({"type": 3, "timestamp": t, "data": {"source": 2, "type": 5, "id": id}})
}

/// #1045: a click in a field of a `data-feature` form puts the focus in
/// the field (or finds it there): typing seconds later does not make it
/// dead. A click on the form's submit button that nothing answers still
/// is, and a click on the field's label is a click in the field.
#[test]
fn a_click_in_a_field_of_a_feature_form_is_not_dead_but_its_button_can_be() {
    let in_field = |events: Vec<Value>| {
        let mut all = vec![meta(0), form_page(10)];
        all.extend(events);
        all.extend([typed(5_000, 21, "***"), mouse_move(9_000)]);
        let b = build(
            &recording(all),
            &[clicked(2_010, "add-task", false)],
            None,
            None,
            LINK,
        );
        assert!(of(&b, Kind::DeadClick).is_empty(), "{:?}", b.moments);
        assert_eq!(of(&b, Kind::Click).len(), 1, "{:?}", b.moments);
    };
    // The click moves the focus into the field.
    in_field(vec![click(2_000, 21), focus(2_000, 21)]);
    // The field already had the focus: no event follows the click.
    in_field(vec![click(2_000, 21)]);
    // A click on the label's text, the field already focused.
    in_field(vec![click(2_000, 24)]);
    // A click on a label wrapping its field.
    in_field(vec![click(2_000, 32)]);

    // Nothing answers: the submit button, a label naming no element, a
    // label that is a control, a checkbox that did not change.
    for id in [22, 25, 26, 29] {
        let rec = recording(vec![
            meta(0),
            form_page(10),
            click(2_000, id),
            mouse_move(9_000),
        ]);
        let b = build(&rec, &[clicked(2_010, "add-task", false)], None, None, LINK);
        assert_eq!(of(&b, Kind::DeadClick).len(), 1, "{id} {:?}", b.moments);
    }
}

/// #1104: a search with no result and a click on the app's help are
/// frictions of their own; the search's text is in neither.
#[test]
fn a_search_with_no_result_and_a_help_click_are_moments() {
    let search = |ms: i64, no_result: bool| Tracked {
        no_result,
        ..tracked("$search", ms, "/notes")
    };
    let help = Tracked {
        help: true,
        ..clicked(5_000, "Guide", false)
    };
    let events = [
        tracked("$pageview", 0, "/notes"),
        search(1_000, false),
        search(2_000, true),
        help,
        clicked(8_000, "Save", false),
    ];
    // The recording's click on the help link: nothing on the page answers.
    let rec = recording(vec![
        meta(0),
        snapshot(10),
        click(5_000, 13),
        mouse_move(9_000),
    ]);
    let b = build(&rec, &events, None, None, LINK);
    let found = of(&b, Kind::SearchNoResult);
    assert_eq!(found.len(), 1, "the search that found something is none");
    assert_eq!(found[0].page.as_deref(), Some("/notes"));
    assert_eq!(of(&b, Kind::Help).len(), 1, "{:?}", b.moments);
    assert!(of(&b, Kind::DeadClick).is_empty(), "help is never dead");
    assert_eq!(of(&b, Kind::Click).len(), 1);
    assert!(b.tally.frictions >= 2, "{:?}", b.tally);
    // Every moment has its line, and the player its markers.
    for m in found.iter().chain(&of(&b, Kind::Help)) {
        assert!(story::line(m).is_some() && story::mark(m).is_some());
    }
    assert_eq!(b.markers.len(), 2, "{:?}", b.markers);
}

/// Three clicks on a button that does nothing are one dead click, under
/// the name the SDK sent: none is left over under its selector.
#[test]
fn repeated_dead_clicks_are_one_moment() {
    let clicks = [2_000, 2_700, 3_400];
    let mut events = vec![meta(0), snapshot(10)];
    events.extend(clicks.map(|t| click(t, 12)));
    events.push(mouse_move(6_000));
    let sent = clicks.map(|t| clicked(t, "Save", false));
    let b = build(&recording(events), &sent, None, None, LINK);
    let dead = of(&b, Kind::DeadClick);
    assert_eq!(dead.len(), 1, "{:?}", b.moments);
    assert_eq!(
        (dead[0].label.as_deref(), dead[0].count),
        (Some("Save"), Some(3))
    );
    assert!(of(&b, Kind::Click).is_empty(), "{:?}", b.moments);

    // The page answers the first click only: the next ones are dead, still
    // one moment.
    let mut events = vec![meta(0), snapshot(10)];
    events.extend(clicks.map(|t| click(t, 12)));
    events.extend([mutation(2_100), mouse_move(6_000)]);
    let b = build(&recording(events), &sent, None, None, LINK);
    assert_eq!(of(&b, Kind::DeadClick).len(), 1, "{:?}", b.moments);
    assert!(of(&b, Kind::Click).is_empty(), "{:?}", b.moments);
}

/// A read cut at the engine's rows goes on with the sessions it did not
/// hold whole: a busy batch loses no event of its last sessions.
#[tokio::test]
async fn a_busy_batch_reads_every_session_whole() {
    use crate::whole::tests::{engine, event};
    let all: Vec<_> = (0..3)
        .flat_map(|s| {
            (0..4).map(move |i| {
                let mut e = event("u", &format!("s{s}"), "$pageview");
                e.uuid = format!("{s}-{i}");
                e.path = Some(format!("/p{i}"));
                e.timestamp += Duration::seconds(i);
                e
            })
        })
        .collect();
    let ids: Vec<String> = ["s2", "s0", "s1", "s9"].map(str::to_owned).into();
    let help = crate::searches::help_sql(None);
    let now = Utc::now();
    // With 3 rows, a session fills a read alone: its first events, and the
    // next sessions are still read.
    for (max_rows, each) in [(100, 4), (5, 4), (3, 3)] {
        let (_dir, q) = engine(&all, max_rows);
        let src = crate::source(None);
        let got = tracked_many(&q, "p", &src, &ids, now, now, &help)
            .await
            .unwrap();
        let read: Vec<usize> = got.values().map(Vec::len).collect();
        assert_eq!(read, [each; 3], "{max_rows} rows a read: {got:?}");
        assert_eq!(got["s2"][0].path.as_deref(), Some("/p0"));
    }
}

/// A number no SDK sends is no number: the session is still read.
#[tokio::test]
async fn a_number_out_of_range_never_fails_the_read() {
    use crate::whole::tests::{engine, event};
    let mut e = event("u", "s1", "$request_failed");
    e.properties = json!({ "$status": u64::MAX, "$depth": u64::MAX }).to_string();
    let (_dir, q) = engine(&[e], 100);
    let (src, help) = (crate::source(None), crate::searches::help_sql(None));
    let got = super::tracked(&q, "p", &src, "s1", Utc::now(), &help)
        .await
        .unwrap();
    assert_eq!(got.len(), 1);
    assert_eq!((got[0].status, got[0].depth), (None, None));
}
