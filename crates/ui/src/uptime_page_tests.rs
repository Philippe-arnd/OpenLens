use super::*;
use openlens_engine::slo::{Report, Slo, WindowFigure};

const P: ProjectInfo<'_> = ProjectInfo {
    id: "d",
    name: "D",
    key: "k",
};

fn window(label: &'static str, availability: Option<f64>) -> WindowFigure {
    WindowFigure {
        label,
        availability,
        measured_seconds: 36_000,
        window_seconds: 604_800,
        fully_measured: false,
        unmeasured_seconds: 0,
        maintenance_seconds: 0,
        incidents: 0,
        p95_ms: None,
    }
}

fn goal(spent_seconds: i64) -> Slo {
    Slo {
        target: 0.999,
        availability: Some(0.9993),
        budget_seconds: 2_592,
        spent_seconds,
        left_seconds: (2_592 - spent_seconds).max(0),
        burn_1h: None,
        burn_1d: None,
    }
}

fn view(slo: Option<Slo>) -> UptimeView<'static> {
    UptimeView {
        state: "up",
        since: None,
        last_event: None,
        url: Some("https://shop.example/".into()),
        maintenance: MaintenanceView::default(),
        ms: (Some(180), Some(420)),
        incidents: Vec::new(),
        outages: Vec::new(),
        told_unread: false,
        older: None,
        before: None,
        range: None,
        last: Vec::new(),
        days: Vec::new(),
        response: None,
        more: None,
        tz: "UTC".into(),
        days_avail: None,
        days_measured: 0,
        notices: None,
        availability: AvailabilityView {
            reports: vec![Report {
                environment: "production".into(),
                windows: vec![
                    window("24h", Some(1.0)),
                    window("7d", None),
                    window("30d", Some(0.9993)),
                ],
                slo,
                target_unread: None,
            }],
            repair: None,
            admin: false,
        },
        jobs: CheckInsView::default(),
    }
}

/// The part of a page between two marks.
fn part<'a>(html: &'a str, from: &str, to: &str) -> &'a str {
    let rest = &html[html.find(from).unwrap()..];
    &rest[..rest.find(to).unwrap_or(rest.len())]
}

fn how_much(v: &UptimeView<'_>) -> String {
    let html = uptime(&P, v).into_string();
    part(&html, "id=\"availability\"", "</section>").to_owned()
}

/// The last 30 days take a colour from the owner's goal, and from nothing
/// else; over the time it allows, words say it too.
#[test]
fn the_colour_of_thirty_days_is_against_the_goal_only() {
    let none = how_much(&view(None));
    assert!(none.contains("No goal is set"), "{none}");
    for tone in ["tone-better", "tone-worse", "tone-close"] {
        assert!(!none.contains(tone), "{tone} without a goal: {none}");
    }
    let good = how_much(&view(Some(goal(1_740))));
    assert!(good.contains("tone-better") && good.contains("Within the time the goal allows"));
    assert!(good.contains("99.9% or more") && good.contains("29 min"));
    assert!(!good.contains("tone-worse"));
    let over = how_much(&view(Some(goal(9_000))));
    assert!(over.contains("tone-worse") && over.contains("Over the time the goal allows"));
    assert!(over.contains("Nothing is left") && !over.contains("tone-better"));
}

/// A period too little checked has no number: never a rounded 100%.
#[test]
fn a_period_too_little_checked_is_still_measuring() {
    let html = how_much(&view(None));
    assert!(html.contains("measuring, 10 h of 7 days"), "{html}");
    assert_eq!(html.matches("100.00%").count(), 1, "the 24 hours: {html}");
}

/// Without an address nothing is measured: the step to set it, and no
/// figure that could read as fine.
#[test]
fn without_an_address_the_page_asks_for_it() {
    let mut v = view(None);
    v.url = None;
    v.state = "off";
    let html = uptime(&P, &v).into_string();
    assert!(html.contains("Set the app address"));
    for figure in ["How much it is up", "Day by day", "When it was down"] {
        assert!(!html.contains(figure), "{figure}");
    }
}

/// The part *When it was down* has the times without an answer and when the
/// users were told; an unread announcement is not "not told".
#[test]
fn an_outage_says_when_the_users_were_told() {
    let outage = |minutes, told: Option<i64>| OutageRow {
        cause: "<b>no answer</b>".into(),
        start: "2026-12-06 10:12".into(),
        minutes,
        open: false,
        told: told.map(|minutes| Told {
            announcement: 1,
            minutes,
        }),
    };
    let mut v = view(None);
    v.outages = vec![outage(18, Some(6)), outage(11, None), outage(9, Some(0))];
    let html = uptime(&P, &v).into_string();
    let down = part(&html, "id=\"down-h\"", "</section>");
    for said in ["After 6 min", "Not told", "At once"] {
        assert!(down.contains(said), "{said}: {down}");
    }
    assert!(!down.contains("<b>no answer"));
    assert!(down.contains("href=\"/p/d/uptime?more=1#incidents\""));
    v.told_unread = true;
    let html = uptime(&P, &v).into_string();
    assert!(html.contains("Not known now") && !html.contains("Not told"));
}

/// *More* and its links keep the period and the page of incidents.
#[test]
fn more_is_in_the_address_with_what_is_already_there() {
    let mut v = view(None);
    v.range = Some("7d");
    let closed = uptime(&P, &v).into_string();
    assert!(closed.contains("href=\"/p/d/uptime?range=7d&amp;more=1#more\""));
    assert!(!closed.contains("id=\"maintenance\"") && !closed.contains("id=\"incidents\""));
    v.more = Some(UptimeMore::default());
    v.before = Some(9);
    v.older = Some(4);
    let open = uptime(&P, &v).into_string();
    assert!(open.contains("href=\"/p/d/uptime?range=7d#more\""));
    assert!(open.contains("href=\"/p/d/uptime?range=7d&amp;before=4&amp;more=1#incidents\""));
    assert!(open.contains("href=\"/p/d/uptime?range=7d&amp;more=1#incidents\""));
    assert!(open.contains("id=\"maintenance\"") && open.contains("id=\"incidents\""));
    assert!(!open.contains(" style="));
}

/// A reader sees the same numbers and no button that changes something.
#[test]
fn a_reader_has_no_button() {
    let mut v = view(None);
    let html = uptime(&P, &v).into_string();
    assert!(!html.contains("plan-maintenance") && !html.contains("set-target"));
    // Their page loads again by its header; one with forms by the script,
    // which leaves alone what is being typed.
    assert!(!html.contains("data-reload"));
    v.maintenance.admin = true;
    v.availability.admin = true;
    let html = uptime(&P, &v).into_string();
    assert!(html.contains("data-reload=\"60\"") && html.contains("/assets/dialog/"));
    for id in ["plan-maintenance", "set-target"] {
        assert!(html.contains(&format!("popovertarget=\"{id}\"")));
        assert!(html.contains(&format!("id=\"{id}\"")));
    }
}
