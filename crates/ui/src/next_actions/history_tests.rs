//! The History tab (#1332).

use openlens_engine::commands::actions::Counts;

use super::*;

const P: ProjectInfo<'static> = ProjectInfo {
    id: "p1",
    name: "App",
    key: "",
};

fn past(id: &str, state: Outcome, standing: Standing) -> Past {
    let decision = match state {
        Outcome::Dismissed => "dismissed",
        _ => "approved",
    };
    Past {
        id: id.into(),
        title: format!("Fix {id}"),
        proposed_title: None,
        decision,
        day: "2025-12-09".into(),
        state,
        reason: (state == Outcome::Dismissed).then(|| "Too much work".into()),
        issue: None,
        release: (state == Outcome::Shipped).then(|| "v2.4".into()),
        shipped: (state == Outcome::Shipped).then(|| "2025-12-12".into()),
        measure: (state == Outcome::Shipped).then(|| Measured {
            metric: "error_rate".into(),
            label: "Sessions with errors".into(),
            share: true,
            before: Some(0.10),
            expected: Some(0.03),
            now: Some(0.05),
            low: Some(0.04),
            high: Some(0.06),
            standing,
            ..Measured::default()
        }),
        conclusion: None,
    }
}

fn history(rows: Vec<Past>) -> History {
    History {
        counts: Counts {
            all: rows.len(),
            ..Counts::default()
        },
        rows,
        page: 1,
        pages: 1,
        calibration: Vec::new(),
    }
}

fn page(h: &History, filter: &str, undo: &BTreeMap<String, Made>, admin: bool) -> String {
    let v = PastView {
        history: h,
        filter,
        undo,
        waiting: Some(2),
        last: "Not analysed yet".into(),
    };
    render(next_history(&P, &v, admin))
}

#[test]
fn each_state_has_its_word_and_none_judges() {
    let h = history(vec![
        past("a", Outcome::Shipped, Standing::Better),
        past("b", Outcome::Shipped, Standing::Close),
        past("c", Outcome::Shipped, Standing::Worse),
        past("d", Outcome::Shipped, Standing::None),
        past("e", Outcome::UnderWay, Standing::None),
        past("f", Outcome::Dismissed, Standing::None),
        past("g", Outcome::Dropped, Standing::None),
    ]);
    let html = page(&h, "all", &BTreeMap::new(), true);
    let states: Vec<&str> = html
        .split("<div class=\"h-state\">")
        .skip(1)
        .map(|s| {
            let s = &s[..s.find("</span>").unwrap()];
            &s[s.rfind('>').unwrap() + 1..]
        })
        .collect();
    assert_eq!(
        states,
        [
            "Better than expected",
            "Too close to call",
            "Below what was expected",
            "Shipped",
            "Under way",
            "Dismissed",
            "Closed without being done",
        ]
    );
    assert!(!html.contains("Worked") && !html.contains("Did not work"));
    // The line says every value to a screen reader.
    assert!(html.contains("Better than expected. Between"), "{html}");
    assert!(html.contains("Your agent opens the ticket."), "{html}");
    assert!(html.contains("Too much work"), "{html}");
}

#[test]
fn a_row_without_a_measure_says_why_and_the_others_stay() {
    let mut unread = past("a", Outcome::Shipped, Standing::None);
    unread.measure = Some(Measured {
        label: "Sessions with errors".into(),
        share: true,
        before: Some(0.10),
        missing: Some("Nothing is read yet: a day is counted once it is over."),
        ..Measured::default()
    });
    let h = history(vec![unread, past("b", Outcome::Shipped, Standing::Better)]);
    let html = page(&h, "all", &BTreeMap::new(), true);
    assert!(html.contains("since 12 December 2025"), "{html}");
    assert!(html.contains("Nothing is read yet"), "{html}");
    assert!(html.contains("Before: 10%."), "{html}");
    assert!(html.contains("Better than expected"), "{html}");
}

#[test]
fn the_filter_and_the_page_keep_each_other() {
    let mut h = history(vec![past("a", Outcome::Shipped, Standing::Better)]);
    h.pages = 3;
    h.page = 2;
    let html = page(&h, "shipped", &BTreeMap::new(), true);
    let next = "href=\"/p/p1/actions/history?state=shipped&amp;page=3\"";
    assert!(html.contains(next), "{html}");
    h.page = 3;
    let html = page(&h, "shipped", &BTreeMap::new(), true);
    assert!(!html.contains("Show the older ones"), "{html}");
}

#[test]
fn only_the_dismissal_that_hides_it_can_be_undone() {
    let mut old = past("a", Outcome::Dismissed, Standing::None);
    old.day = "2025-10-01".into();
    let h = history(vec![past("a", Outcome::Dismissed, Standing::None), old]);
    let made = Made {
        id: "d1".into(),
        decision: Choice::Dismissed,
        day: "2025-12-09".into(),
    };
    let undo = BTreeMap::from([("a".to_owned(), made)]);
    let html = page(&h, "all", &undo, true);
    assert_eq!(html.matches("/actions/a/undo\"").count(), 1, "{html}");
    assert!(!page(&h, "all", &undo, false).contains("/undo\""));
}

#[test]
fn the_sentence_counts_the_agent_and_the_people_apart() {
    let mut h = history(Vec::new());
    let html = page(&h, "all", &BTreeMap::new(), true);
    assert!(html.contains("No prediction of your agent is checked yet."));
    assert!(html.contains("Nothing was decided yet."), "{html}");
    let of = |author, judged, right| Calibration {
        author,
        judged,
        right,
        brier: None,
    };
    h.calibration = vec![of(Author::Agent, 9, 6), of(Author::Person, 1, 1)];
    let html = page(&h, "all", &BTreeMap::new(), true);
    assert!(html.contains("Of 9 predictions checked, <strong>6 were right</strong>."));
    assert!(html.contains("Of 1 prediction checked, <strong>1 was right</strong>."));
}

#[test]
fn rows_go_under_today_then_their_month() {
    let today = chrono::NaiveDate::from_ymd_opt(2026, 1, 5).unwrap();
    for (day, name) in [
        ("2026-01-05", "Today"),
        ("2026-01-04", "January"),
        ("2025-12-31", "December 2025"),
        ("", "No date"),
    ] {
        assert_eq!(month(day, today), name);
    }
}
