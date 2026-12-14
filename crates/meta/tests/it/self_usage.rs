//! OpenLens's own footprint (#990): one row per UTC day, its memory
//! samples aggregated, starts counted, rows past 90 days removed.

use chrono::{Days, TimeZone, Utc};
use openlens_meta::Meta;
use openlens_meta::self_usage::KEEP_DAYS;

#[test]
fn a_day_aggregates_its_samples_and_counts_its_starts() {
    let m = Meta::in_memory().unwrap();
    let t0 = Utc.with_ymd_and_hms(2026, 3, 1, 8, 0, 0).unwrap();
    m.record_self_start(t0).unwrap();
    for (i, rss) in [300u64, 120, 480, 250].into_iter().enumerate() {
        let at = t0 + chrono::Duration::minutes(i64::try_from(i).unwrap() + 1);
        m.record_self_sample(at, rss * 1_000_000, Some(5_000))
            .unwrap();
    }
    // A restart later that day, then a sample with no disk measurement
    // yet: the last measured bytes stay.
    let later = t0 + chrono::Duration::hours(3);
    m.record_self_start(later).unwrap();
    m.record_self_sample(later, 200_000_000, None).unwrap();
    let days = m.self_usage_days(later).unwrap();
    assert_eq!(days.len(), 1);
    let d = &days[0];
    let (min, mean, max) = (
        d.rss_min_bytes.unwrap(),
        d.rss_mean_bytes.unwrap(),
        d.rss_max_bytes.unwrap(),
    );
    assert!(min <= mean && mean <= max, "{d:?}");
    assert!(min < max, "{d:?}");
    assert_eq!(d.samples, 5);
    assert_eq!(d.restarts, 2);
    assert_eq!(d.data_bytes, Some(5_000));
    // The next UTC day is a row of its own.
    let next = t0 + chrono::Duration::days(1);
    m.record_self_sample(next, 100_000_000, Some(6_000))
        .unwrap();
    let days = m.self_usage_days(next).unwrap();
    assert_eq!(days.len(), 2);
    assert!(days[0].day < days[1].day);
    assert_eq!(days[1].restarts, 0);
}

#[test]
fn rows_past_90_days_are_removed() {
    let m = Meta::in_memory().unwrap();
    let old = Utc.with_ymd_and_hms(2026, 1, 1, 12, 0, 0).unwrap();
    m.record_self_start(old).unwrap();
    m.record_self_sample(old, 1_000, None).unwrap();
    let within = old + Days::new(KEEP_DAYS);
    m.record_self_sample(within, 1_000, None).unwrap();
    assert_eq!(m.self_usage_days(within).unwrap().len(), 2);
    let past = old + Days::new(KEEP_DAYS + 1);
    m.record_self_sample(past, 1_000, None).unwrap();
    let days = m.self_usage_days(past).unwrap();
    assert!(days.iter().all(|d| d.day != "2026-01-01"), "{days:?}");
    assert_eq!(days.len(), 2);
}
