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
