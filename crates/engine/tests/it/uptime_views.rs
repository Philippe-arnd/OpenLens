//! The uptime views of the status pages and the Uptime page (D-199): each
//! says the same as the availability figures of D-145.

use chrono::{DateTime, Utc};
use openlens_engine::commands::Host;
use openlens_engine::slo;
use openlens_engine::slo::views::{self, SLOT_SECS};
use openlens_meta::maintenance::NewWindow;
use openlens_meta::{Meta, Probe};

use crate::maintenance::TestHost;

const DAY: i64 = 86_400;

fn at(t: i64) -> DateTime<Utc> {
    DateTime::from_timestamp(t, 0).unwrap()
}

/// Now, on a whole minute.
fn now() -> i64 {
    Utc::now().timestamp() / 60 * 60
}

/// A check of production every minute over `[from, to)`, but in `gap`.
fn probe(m: &Meta, project: &str, from: i64, to: i64, gap: std::ops::Range<i64>) {
    let ok = Probe {
        ok: true,
        status: Some(200),
        ms: Some(80),
        error: None,
    };
    for t in (from..to).step_by(60).filter(|t| !gap.contains(t)) {
        m.record_check_in(project, "production", t, &ok).unwrap();
    }
}

fn down(m: &Meta, project: &str, from: i64, to: i64) {
    let id = m.start_incident(project, "down", from, "HTTP 503").unwrap();
    m.end_incident(id, to).unwrap();
}

/// #1153: a short outage shows in its slot alone, a gap is not measured,
/// planned maintenance is not down time, and the slots add up to the
/// 24-hour figure.
#[tokio::test]
async fn the_last_day_shows_outages_gaps_and_maintenance_as_the_24_hour_figure() {
    let (h, p) = TestHost::new();
    let m = h.meta();
    let now = now();
    let slot = |k: i64| now - DAY + k * SLOT_SECS;
    probe(m, &p.id, now - DAY, now, slot(60)..slot(62));
    // Four minutes down within slot 40, and ten during maintenance.
    down(m, &p.id, slot(40) + 300, slot(40) + 540);
    down(m, &p.id, slot(80) + 60, slot(80) + 660);
    m.add_maintenance(
        &p.id,
        &NewWindow {
            starts_at: slot(80),
            ends_at: slot(82),
            components: &["production".to_owned()],
            text: "Upgrade",
            created_by: "test",
            now,
        },
    )
    .unwrap();

    let slots = views::last_day(m, &p.id, "production", at(now)).unwrap();
    assert_eq!(slots.first().map(|s| s.at), Some(now - DAY));
    assert_eq!(slots.last().map(|s| s.at + SLOT_SECS), Some(now));
    for (k, s) in slots.iter().enumerate() {
        let expected = match k {
            40 => "down",
            60 | 61 => "none",
            80 | 81 => "maintenance",
            _ => "up",
        };
        assert_eq!(s.state, expected, "slot {k}: {s:?}");
    }
    assert_eq!(slots[40].down_seconds, 240);
    assert_eq!(slots[60].unmeasured_seconds, SLOT_SECS);

    // The same down and measured time as the 24-hour figure, also when
    // the window does not start on a minute.
    for t in [now, now + 17] {
        let slots = views::last_day(m, &p.id, "production", at(t)).unwrap();
        let r = slo::report(m, &p.id, "production", "UTC", at(t)).unwrap();
        let day = r.windows.iter().find(|w| w.label == "24h").unwrap();
        let lost: i64 = slots.iter().map(|s| s.unmeasured_seconds).sum();
        let measured = DAY - day.maintenance_seconds - lost;
        assert_eq!(measured, day.measured_seconds);
        let down: i64 = slots.iter().map(|s| s.down_seconds).sum();
        assert_eq!(
            day.availability,
            Some((measured - down) as f64 / measured as f64)
        );
    }
}

/// An app that was never checked has no slot that looks up.
#[tokio::test]
async fn an_app_never_checked_has_no_slot_up() {
    let (h, p) = TestHost::new();
    let slots = views::last_day(h.meta(), &p.id, "production", at(now())).unwrap();
    assert!(!slots.is_empty() && slots.iter().all(|s| s.state == "none"));
}

/// #1154: a gap in the checks breaks the line, in the raw checks and in
/// the stored days, and an unknown period is the default.
#[tokio::test]
async fn a_gap_breaks_the_response_times_and_an_unknown_period_is_the_default() {
    let (h, p) = TestHost::new();
    let m = h.meta();
    let now = now();
    let gap = now - 10 * 3600..now - 9 * 3600;
    probe(m, &p.id, now - DAY, now, gap.clone());
    let times =
        |range: &str| views::response_times(m, &p.id, "production", range, at(now)).unwrap();
    let day = times("24h");
    let half = day.step_seconds / 2;
    assert!(
        day.points
            .iter()
            .all(|p| p.at + half <= gap.start || p.at - half >= gap.end),
        "nothing where nothing was checked: {day:?}"
    );
    // The first point, and the one after the gap, start a line.
    let starts: Vec<i64> = day
        .points
        .iter()
        .filter(|p| !p.joined)
        .map(|p| p.at - half)
        .collect();
    assert_eq!(starts, [now - DAY, gap.end]);
    let week = times("7d");
    assert!(week.points.iter().filter(|p| !p.joined).count() > 1);
    for unknown in ["", "1y", "24H", "<script>"] {
        assert_eq!(views::range(Some(unknown)), day.range);
        assert_eq!(times(unknown), day);
    }
    assert_eq!(views::range(None), day.range);

    // Stored days: three days, one not checked, two days.
    let (h, p) = TestHost::new();
    let m = h.meta();
    let today = now - now.rem_euclid(DAY);
    probe(
        m,
        &p.id,
        today - 6 * DAY,
        today,
        today - 3 * DAY..today - 2 * DAY,
    );
    openlens_engine::commands::uptime::rebuild_recent(m, &p.id, at(now));
    for (range, days) in [("30d", 30), ("90d", 90)] {
        let r = views::response_times(m, &p.id, "production", range, at(now)).unwrap();
        assert_eq!(r.to - r.from, days * DAY);
        let joined: Vec<bool> = r.points.iter().map(|p| p.joined).collect();
        assert_eq!(joined, [false, true, true, false, true], "{range}");
    }
}

/// #1155: a month's figure is the one of its days, a month too little
/// measured has none, the days before the first check are not measured,
/// and a day has the state of its daily bar.
#[tokio::test]
async fn the_calendar_agrees_with_the_days_and_their_bars() {
    let (h, p) = TestHost::new();
    let m = h.meta();
    // The last day of a month, late in the evening.
    let day = |s: &str| {
        chrono::NaiveDate::parse_from_str(s, "%Y-%m-%d")
            .unwrap()
            .and_time(chrono::NaiveTime::MIN)
            .and_utc()
            .timestamp()
    };
    let now = day("2026-12-01") - 600;
    let write = |d: &str, down: i64| {
        let from = day(d);
        if down > 0 {
            self::down(m, &p.id, from + 3600, from + 3600 + down);
        }
        probe(m, &p.id, from, (from + DAY).min(now), 0..0);
        let date = at(from).date_naive();
        m.rebuild_uptime_day(&p.id, "production", date, now)
            .unwrap();
    };
    // Four days of October, November from the 10th.
    for d in 28..=31 {
        write(&format!("2026-10-{d}"), 0);
    }
    for d in 10..=30 {
        let down = match d {
            12 => 2 * 3600,
            20 => 600,
            _ => 0,
        };
        write(&format!("2026-11-{d}"), down);
    }

    let months = views::calendar(m, &p.id, "production", at(now)).unwrap();
    assert_eq!(months.len() as u32, views::MONTHS);
    let of = |name: &str| months.iter().find(|x| x.month == name).unwrap();
    let (oct, nov) = (of("2026-10"), of("2026-11"));
    assert_eq!((oct.days.len(), nov.days.len()), (31, 30));
    assert_eq!(oct.availability, None, "four days are too little");
    assert!(oct.days[..27].iter().all(|d| d.state == "none"));

    let today = at(now).date_naive();
    let first = today.checked_sub_days(chrono::Days::new(89)).unwrap();
    let bars =
        openlens_engine::commands::uptime::days(m, &p.id, "production", first, today, at(now))
            .unwrap()
            .days;
    let (mut up, mut measured) = (0, 0);
    for d in &nov.days {
        let bar = bars.iter().find(|b| b.day == d.day).unwrap();
        assert_eq!(d.state, bar.state, "{}", d.day);
        up += bar.up_seconds;
        measured += bar.stats.as_ref().map_or(0, |s| s.measured_seconds);
    }
    assert_eq!(
        (nov.days[11].state, nov.days[19].state),
        ("down", "partial")
    );
    let figure = nov.availability.unwrap();
    assert!(
        (figure - up as f64 / measured as f64).abs() < 1e-6,
        "{figure} for {up} of {measured} s"
    );
    let report = slo::report(m, &p.id, "production", "UTC", at(now)).unwrap();
    let month = report.windows.iter().find(|w| w.label == "month").unwrap();
    assert_eq!(nov.availability, month.availability, "the report's own");
}
