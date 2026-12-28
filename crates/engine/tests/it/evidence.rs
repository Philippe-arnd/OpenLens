//! The evidence reads (#1095, #1096, #1100) on stored events: what each side
//! counts, which way the range falls on planted changes, and the periods of
//! a chart.

use chrono::{Duration, NaiveDate, Utc};
use openlens_engine::commands::tickets::{Measure as Measured, MeasureInput};
use openlens_engine::commands::{Caller, Command, Host};
use openlens_engine::control_chart::Rules;
use openlens_engine::evidence::budget;
use openlens_engine::evidence::chart::{self, Series};
use openlens_engine::evidence::compare::{Basis, Comparison, Request, read};
use openlens_engine::evidence::{Measure, Scope};
use openlens_engine::{EngineError, Filters};
use openlens_event::Event;
use openlens_featuremap::{FeatureMap, parse};
use openlens_query::QueryEngine;

use super::lifecycle::{ev, store};
use super::next_actions::Shop;

const DAY: i64 = 24 * 60;

fn map() -> FeatureMap {
    parse(
        "features:\n  - key: search\n    name: Search\n    entry: { routes: ['/search'] }\n    success: search_done\n\
         \x20 - key: export\n    name: Export\n    entry: { routes: ['/export'] }\n    success: exported\n",
    )
    .map
    .unwrap()
}

fn day(days_ago: i64) -> NaiveDate {
    (Utc::now() - Duration::days(days_ago)).date_naive()
}

fn ask(basis: Basis, from: Option<i64>) -> Request {
    Request {
        basis,
        from: from.map(day),
        to: None,
        base_from: None,
        base_to: None,
        effect: 0.05,
        false_alarm: 0.05,
    }
}

async fn compare(
    q: &QueryEngine,
    map: &FeatureMap,
    measure: Measure,
    feature: Option<&str>,
    r: &Request,
) -> Result<Comparison, EngineError> {
    let f = Filters::default();
    let scope = Scope {
        q,
        project: "p",
        map: Some(map),
        f: &f,
        measure,
        feature,
    };
    read(&scope, r).await
}

/// `n` sessions of as many people, `mins` ago: each opens the search, and
/// one in `every` meets `event`.
fn sessions(name: &str, n: usize, mins: i64, event: &str, every: usize) -> Vec<Event> {
    let mut out = Vec::new();
    for i in 0..n {
        let (who, s) = (format!("{name}-{i}"), format!("s-{name}-{i}"));
        out.push(ev(&who, "$pageview", &s, mins, "/search", "{}"));
        if i % every == 0 {
            out.push(ev(&who, event, &s, mins, "/search", "{}"));
        }
    }
    out
}

fn on(mut events: Vec<Event>, release: &str, flags: Option<&str>) -> Vec<Event> {
    for e in &mut events {
        e.release = Some(release.into());
        e.flags = flags.map(Into::into);
    }
    events
}

/// #1095: a release whose sessions fail far more often than those before
/// it. The old release still in use, and a session still open, are on
/// neither side.
#[tokio::test]
async fn a_release_is_read_against_the_days_before_it() {
    let mut evs = Vec::new();
    for d in 3..9 {
        evs.extend(sessions(&format!("old{d}"), 40, d * DAY, "$error", 20));
    }
    evs.extend(on(sessions("new", 90, DAY, "$error", 3), "v2", None));
    evs.extend(sessions("tab", 7, DAY, "$error", 1));
    evs.extend(on(sessions("open", 5, 3, "$error", 1), "v2", None));
    let (_dir, q) = store(&evs);
    let m = map();
    let release = |name: &str| ask(Basis::Release(name.into()), None);
    let c = compare(&q, &m, Measure::Errors, None, &release("v2"))
        .await
        .unwrap();
    assert_eq!((c.before.of, c.before.count), (240, 12), "{c:?}");
    assert_eq!((c.after.of, c.after.count, c.after.people), (90, 30, 90));
    assert_eq!(c.after.days.from, day(1));
    let r = c.read.unwrap();
    assert!(r.excludes_zero && r.low > 0.0 && r.p_value < 0.05, "{r:?}");
    assert_eq!(c.first_excluded, Some(day(1)));
    assert!(
        (c.looks.last().unwrap().difference - r.difference).abs() < 1e-9,
        "the last look holds every session: {:?}",
        c.looks
    );
    // On a feature nobody opened, there is nothing to compare.
    let none = compare(&q, &m, Measure::Errors, Some("export"), &release("v2"))
        .await
        .unwrap();
    assert!(none.read.is_none() && none.looks.is_empty(), "{none:?}");
    let ghost = compare(&q, &m, Measure::Errors, None, &release("v9' OR 1=1")).await;
    assert!(matches!(ghost, Err(EngineError::InvalidFilter(_))));
}

/// #1095: a gain that disappears. The first period is above the days
/// before it; the later one is below the first.
#[tokio::test]
async fn a_gain_that_faded_shows_between_the_two_periods() {
    let mut evs = Vec::new();
    for (d, every) in [(20, 5), (19, 5), (12, 1), (11, 1), (3, 5), (2, 5)] {
        evs.extend(sessions(
            &format!("p{d}"),
            60,
            d * DAY,
            "search_done",
            every,
        ));
    }
    let (_dir, q) = store(&evs);
    let m = map();
    let gain = Request {
        to: Some(day(10)),
        ..ask(Basis::Periods, Some(13))
    };
    let c = compare(&q, &m, Measure::TaskCompletion, Some("search"), &gain)
        .await
        .unwrap();
    assert_eq!((c.before.of, c.after.of, c.after.count), (120, 120, 120));
    assert!(c.higher_is_better && c.read.unwrap().low > 0.0);
    let fade = Request {
        base_from: Some(day(13)),
        base_to: Some(day(10)),
        ..ask(Basis::Periods, Some(4))
    };
    let c = compare(&q, &m, Measure::TaskCompletion, None, &fade)
        .await
        .unwrap();
    assert_eq!((c.before.count, c.after.count), (120, 24));
    assert!(c.read.unwrap().high < 0.0);
}

/// #1095: a flag splits the same days, and a flag that hides a feature
/// leaves that feature's tasks out of both sides (D-176).
#[tokio::test]
async fn a_flag_compares_the_same_days_with_and_without_it() {
    let mut evs = on(
        sessions("with", 80, 2 * DAY, "search_done", 1),
        "v1",
        Some("other,retire-export"),
    );
    evs.extend(sessions("without", 80, 2 * DAY, "search_done", 4));
    evs.push(ev(
        "without-0",
        "$click",
        "s-without-0",
        2 * DAY,
        "/export",
        "{}",
    ));
    let (_dir, q) = store(&evs);
    let m = map();
    let flag = |key: &str| ask(Basis::Flag(key.into()), Some(3));
    let c = compare(
        &q,
        &m,
        Measure::TaskCompletion,
        None,
        &flag("retire-export"),
    )
    .await
    .unwrap();
    assert_eq!((c.before.of, c.after.of), (80, 80), "{c:?}");
    assert_eq!((c.before.count, c.after.count), (20, 80));
    assert_eq!(c.before.days, c.after.days);
    assert!(c.read.unwrap().low > 0.0);
    let bad = compare(&q, &m, Measure::Errors, None, &flag("a' OR 1=1")).await;
    assert!(matches!(bad, Err(EngineError::InvalidFilter(_))));
}

/// One heavy user is not a crowd: the same shares over few people allow
/// less than over many.
#[tokio::test]
async fn sessions_of_the_same_people_widen_the_range() {
    let build = |heavy: bool| {
        let mut evs = Vec::new();
        for (side, d, bad) in [("a", 5, 1), ("b", 1, 3)] {
            for i in 0..100 {
                // Heavy: 10 people of 10 sessions, `bad` of whom always fail.
                let who = if heavy { i / 10 } else { i };
                let fails = i / 10 < bad;
                let (who, s) = (format!("{side}{who}"), format!("{side}-{i}"));
                evs.push(ev(&who, "$pageview", &s, d * DAY, "/search", "{}"));
                if fails {
                    evs.push(ev(&who, "$error", &s, d * DAY, "/search", "{}"));
                }
            }
        }
        evs
    };
    let m = map();
    let mut widths = Vec::new();
    for heavy in [false, true] {
        let (_dir, q) = store(&build(heavy));
        let c = compare(&q, &m, Measure::Errors, None, &ask(Basis::Periods, Some(2)))
            .await
            .unwrap();
        assert_eq!((c.before.count, c.after.count), (10, 30), "{c:?}");
        let r = c.read.unwrap();
        widths.push(r.high - r.low);
    }
    assert!(widths[1] > 1.5 * widths[0], "{widths:?}");
}

/// The measures of single events: an answer, and a Web Vital over its
/// good limit.
#[tokio::test]
async fn answers_and_web_vitals_count_what_they_say() {
    let mut evs = Vec::new();
    for (side, d, bad) in [("a", 5, 1), ("b", 1, 6)] {
        for i in 0..10 {
            let (who, s) = (format!("{side}{i}"), format!("s-{side}{i}"));
            let level = if i < bad { 1 } else { 3 };
            let lcp = if i < bad { 4100 } else { 900 };
            let mood = format!(r#"{{"$level":{level}}}"#);
            let vital = format!(r#"{{"$name":"LCP","$value":{lcp}}}"#);
            evs.push(ev(&who, "$mood", &s, d * DAY, "/search", &mood));
            evs.push(ev(&who, "$vital", &s, d * DAY, "/search", &vital));
        }
    }
    let (_dir, q) = store(&evs);
    let m = map();
    for measure in [Measure::NotGreat, Measure::Lcp] {
        let r = ask(Basis::Periods, Some(2));
        let c = compare(&q, &m, measure, Some("search"), &r).await.unwrap();
        assert_eq!((c.before.of, c.before.count), (10, 1), "{measure:?}");
        assert_eq!((c.after.of, c.after.count), (10, 6), "{measure:?}");
    }
}

/// #1096: the periods of a chart hold what happened in them, the limits
/// come from the baseline alone, and a lasting shift leaves them.
#[tokio::test]
async fn a_chart_counts_whole_periods_and_shows_a_planted_shift() {
    let mut evs = Vec::new();
    for d in 1..=16 {
        // More sessions some days; one in ten fails, then one in two.
        let n = if d % 2 == 0 { 40 } else { 20 };
        let every = if d <= 4 { 2 } else { 10 };
        evs.extend(sessions(&format!("d{d}"), n, d * DAY, "$error", every));
    }
    let (_dir, q) = store(&evs);
    let m = map();
    let f = Filters::default();
    let scope = |measure| Scope {
        q: &q,
        project: "p",
        map: Some(&m),
        f: &f,
        measure,
        feature: None,
    };
    let ask = |series| chart::Request {
        series,
        period_days: 1,
        from: Some(day(4)),
        to: None,
        baseline: Some(12),
        rules: Rules::default(),
    };
    let c = chart::read(
        &scope(Measure::Errors),
        &ask(Series::Share(Measure::Errors)),
    )
    .await
    .unwrap();
    assert_eq!((c.points.len(), c.baseline_periods), (16, 12), "{c:?}");
    let first = &c.points[0];
    assert_eq!((first.days.from, first.of), (day(16), Some(40)));
    assert!(first.baseline && (first.value - 0.1).abs() < 1e-9);
    assert_eq!(c.outside, 4, "{c:?}");
    assert!(c.points.iter().all(|p| p.outside != p.baseline), "{c:?}");
    let quiet = c.points.iter().find(|p| p.of == Some(20)).unwrap();
    assert!(quiet.high > first.high, "wider for a quiet day: {c:?}");
    assert!(c.false_alarms.unwrap().any < 0.5, "{c:?}");

    // Users: one number per day, on an individuals chart.
    let c = chart::read(&scope(Measure::Errors), &ask(Series::ActiveUsers))
        .await
        .unwrap();
    let values: Vec<f64> = c.points.iter().rev().map(|p| p.value).collect();
    assert_eq!(values[..3], [20.0, 40.0, 20.0], "{c:?}");
    assert!(c.points.iter().all(|p| p.of.is_none()));
    assert_eq!(c.outside, 0, "{c:?}");
}

/// Sixty people whose sessions mostly fail or mostly work, `days` ago:
/// person `i` fails as often as `rate(i)` of 10 says. The even ones carry
/// `flag`.
fn regulars(days: &[i64], flag: Option<&str>, rate: impl Fn(usize) -> usize) -> Vec<Event> {
    let mut out = Vec::new();
    for d in days {
        for i in 0..60 {
            let (who, s) = (format!("r{i}"), format!("s-r{i}-{d}"));
            let mut session = vec![ev(&who, "$pageview", &s, d * DAY, "/search", "{}")];
            if (i * 7 + *d as usize * 3) % 10 < rate(i) {
                session.push(ev(&who, "$error", &s, d * DAY, "/search", "{}"));
            }
            let on = flag.filter(|_| i % 2 == 0);
            for e in &mut session {
                e.flags = on.map(Into::into);
            }
            out.extend(session);
        }
    }
    out
}

/// #1100: what people did before the flag takes variance out of its
/// difference; days that already had the flag are not used.
#[tokio::test]
async fn a_flag_is_adjusted_for_what_people_did_before_it() {
    let rate = |i: usize| if (i / 2) % 3 == 0 { 9 } else { 1 };
    let mut evs = regulars(&[14, 13, 12, 11, 10, 9, 8, 7], None, rate);
    evs.extend(regulars(&[6, 5, 4, 3, 2, 1], Some("new-nav"), rate));
    let (_dir, q) = store(&evs);
    let m = map();
    let flag = |from| ask(Basis::Flag("new-nav".into()), Some(from));
    let c = compare(&q, &m, Measure::Errors, None, &flag(6))
        .await
        .unwrap();
    assert_eq!((c.before.of, c.after.of), (180, 180), "{c:?}");
    let a = c.adjusted.unwrap();
    assert_eq!(a.people_before, 60, "{a:?}");
    let (plain, adjusted) = (c.read.unwrap(), a.read.unwrap());
    assert!(a.explained > 0.2, "{plain:?} {adjusted:?}");
    assert!(
        adjusted.high - adjusted.low < plain.high - plain.low,
        "{plain:?} {adjusted:?}"
    );
    let late = compare(&q, &m, Measure::Errors, None, &flag(3))
        .await
        .unwrap();
    let a = late.adjusted.unwrap();
    assert!(a.read.is_none() && a.why.unwrap().contains("already on"));
    // Only a flag splits people of the same days.
    let periods = compare(&q, &m, Measure::Errors, None, &ask(Basis::Periods, Some(6)))
        .await
        .unwrap();
    assert!(periods.adjusted.is_none());
}

/// #1100: the budget reads the traffic of the days there are, and says
/// what a rare measure cannot teach.
#[tokio::test]
async fn a_budget_reads_the_traffic_and_says_when_no_test_can_tell() {
    let mut evs = Vec::new();
    for d in 1..=10 {
        evs.extend(sessions(&format!("d{d}"), 40, d * DAY, "$error", 10));
    }
    evs.push(ev("d1-0", "$click", "s-d1-0", DAY, "/export", "{}"));
    let (_dir, q) = store(&evs);
    let (m, f) = (map(), Filters::default());
    let read = |feature, effect| {
        let scope = Scope {
            q: &q,
            project: "p",
            map: Some(&m),
            f: &f,
            measure: Measure::Errors,
            feature,
        };
        let r = budget::Request {
            effect,
            days: 28,
            false_alarm: 0.05,
            power: 0.8,
            rollout: 0.5,
        };
        async move { budget::read(&scope, &r).await.unwrap() }
    };
    let b = read(None, 0.2).await;
    assert_eq!((b.traffic.days, b.traffic.people), (10, 400), "{b:?}");
    assert!((b.traffic.per_day - 40.0).abs() < 1e-9, "{b:?}");
    assert!((b.traffic.rate.unwrap() - 0.1).abs() < 1e-9, "{b:?}");
    assert!(b.measurable, "{}", b.summary);
    assert!(b.ways.iter().any(|w| w.method == "release"));
    // One session reached the export.
    let rare = read(Some("export"), 0.05).await;
    assert!(!rare.measurable, "{}", rare.summary);
    assert!(rare.summary.starts_with("Not measurable by a test"));
    assert!(rare.ways.iter().any(|w| w.method == "flag_everyone"));
}

/// The day kept with a release is a UTC day: read in the viewer's zone, the
/// hours before it would count as after the change.
#[tokio::test]
async fn a_ticket_is_measured_from_the_utc_day_of_its_release() {
    let (h, p) = Shop::new();
    let shipped = day(5);
    let ticket = serde_json::json!([{
        "fp": "t1", "kind": "error", "subject": "s", "title": "Fewer errors",
        "metric": "error_rate", "created": day(20).to_string(),
        "shipped_in": format!("v2|{shipped}"),
    }]);
    h.meta()
        .set_project_setting(&p.id, "tickets", &ticket.to_string())
        .unwrap();
    // Noon UTC of the day before is already the release's day at UTC+14.
    let visits: Vec<Event> = [("s-before", 1), ("s-after", 0)]
        .into_iter()
        .map(|(session, days_before)| {
            let mut e = ev("ann", "$pageview", session, 0, "/", "{}");
            let noon = shipped.and_hms_opt(12, 0, 0).unwrap().and_utc();
            e.project = p.id.clone();
            e.timestamp = noon - Duration::days(days_before);
            e.received_at = e.timestamp;
            e
        })
        .collect();
    let policy = openlens_storage::FlushPolicy::default();
    let (mut w, _) = openlens_storage::Writer::open(h.data_dir(), policy).unwrap();
    w.append(&visits).unwrap();
    w.flush().unwrap();
    let far = Caller {
        tz: Some("Pacific/Kiritimati".into()),
        ..Caller::default()
    };
    let mut seen = Vec::new();
    for (caller, from) in [
        (&Caller::default(), None),
        (&far, None),
        (&far, Some(shipped.to_string())),
    ] {
        let input = MeasureInput {
            project: p.id.clone(),
            ticket: "t1".into(),
            from,
            ..MeasureInput::default()
        };
        let m = Measured::run(&h, caller, input).await.unwrap();
        let c = m.before_after.as_ref().unwrap();
        let said = m.notes.iter().any(|n| n.contains("UTC days"));
        seen.push((c.before.of, c.after.of, said));
    }
    assert_eq!(seen[0], (1, 1, false));
    assert_eq!(seen[1], (1, 1, true), "the same days for every viewer");
    assert_eq!(seen[2], (0, 2, false), "a day the viewer gives is theirs");
}
