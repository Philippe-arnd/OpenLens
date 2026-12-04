//! One definition of availability on the Uptime page (#914, D-145): the
//! tiles read the Availability block's time-based figure, and a window
//! shows no figure until half of it is measured.

use chrono::{DateTime, Utc};
use openlens_engine::commands::alerts::{self, ProjectInput};
use openlens_engine::commands::{Caller, Command, Host};
use openlens_engine::slo::{self, Report, WindowFigure};
use openlens_meta::{Meta, Probe};

use crate::maintenance::TestHost;

const DAY: i64 = 86_400;

fn at(t: i64) -> DateTime<Utc> {
    DateTime::from_timestamp(t, 0).unwrap()
}

/// A good probe of production every minute over `[from, to)`.
fn probe(m: &Meta, project: &str, from: i64, to: i64) {
    let ok = Probe {
        ok: true,
        status: Some(200),
        ms: Some(80),
        error: None,
    };
    let mut t = from;
    while t < to {
        m.record_check_in(project, "production", t, &ok).unwrap();
        t += 60;
    }
}

fn window<'a>(r: &'a Report, label: &str) -> &'a WindowFigure {
    r.windows.iter().find(|w| w.label == label).unwrap()
}

#[tokio::test]
async fn one_failed_check_shows_no_figure_on_the_tiles_or_the_availability_block() {
    let (h, p) = TestHost::new();
    let m = h.meta();
    m.set_project_setting(&p.id, "app_url", "https://app.example")
        .unwrap();
    let now = Utc::now().timestamp();
    // The first check of a new app address fails: not down yet (two in
    // a row), and one minute is no basis for a figure.
    m.record_check(
        &p.id,
        now - 30,
        false,
        Some(503),
        Some(40),
        Some("HTTP 503"),
    )
    .unwrap();
    let input = ProjectInput {
        project: p.id.clone(),
    };
    let u = alerts::GetUptime::run(&h, &Caller::default(), input)
        .await
        .unwrap();
    let r = slo::report(m, &p.id, "production", "UTC", Utc::now()).unwrap();
    assert_eq!(
        u.status.state, "up",
        "one failed check does not change the header"
    );
    assert_eq!(u.avail, (None, None), "the tiles: no 0.00% from one check");
    for w in &r.windows {
        assert_eq!(
            w.availability, None,
            "{}: no 100.000% from one minute",
            w.label
        );
    }
    assert_eq!(
        u.avail.0,
        window(&r, "24h").availability,
        "the tiles and the block agree"
    );
    assert_eq!(u.avail.1, window(&r, "7d").availability);
    let day = u.windows.iter().find(|w| w.label == "24h").unwrap();
    assert!(day.measured_seconds > 0, "measuring, not empty: {day:?}");
    assert!(!day.fully_measured);
}

#[test]
fn a_window_shows_its_figure_from_half_of_it_measured() {
    let m = Meta::in_memory().unwrap();
    let a = m.create_project("half", None).unwrap();
    let b = m.create_project("under-half", None).unwrap();
    let c = m.create_project("whole", None).unwrap();
    let now = Utc::now().timestamp() / 60 * 60;
    probe(&m, &a.id, now - DAY / 2, now);
    probe(&m, &b.id, now - DAY / 2 + 60, now);
    probe(&m, &c.id, now - DAY, now);
    let day = |id: &str| {
        let r = slo::report(&m, id, "production", "UTC", at(now)).unwrap();
        window(&r, "24h").clone()
    };
    let (half, under, whole) = (day(&a.id), day(&b.id), day(&c.id));
    assert!(under.measured_seconds < half.measured_seconds);
    assert_eq!(half.availability, Some(1.0), "half the day measured: shown");
    assert_eq!(under.availability, None, "a minute less: not yet");
    assert!(
        !half.fully_measured,
        "two decimals while part of it is not measured"
    );
    assert!(whole.fully_measured, "three once all of it is: {whole:?}");
}
