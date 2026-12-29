use chrono::{DateTime, TimeZone, Utc};

use super::hours::Hours;
use super::pass::{Outcome, heard, judge, slots, watching};
use super::read::Got;
use super::*;

fn office() -> Rule {
    Rule {
        state: State::Active,
        condition: Condition::Nothing,
        window_minutes: 120,
        days: ["mon", "tue", "wed", "thu", "fri"].map(Into::into).to_vec(),
        from_hour: Some(8),
        to_hour: Some(19),
        tz: Some("Europe/Paris".into()),
        ..Rule::default()
    }
}

fn at(s: &str) -> DateTime<Utc> {
    s.parse().unwrap()
}

fn above(measure: Measure, value: f64, min_sample: u32) -> Rule {
    Rule {
        state: State::Active,
        measure,
        value: Some(value),
        min_sample,
        ..Rule::default()
    }
}

#[test]
fn a_rule_says_itself_in_plain_words() {
    assert_eq!(
        office().words(),
        "No event for 2 h, Mon to Fri, 8 to 19 (Europe/Paris)"
    );
    let r = Rule {
        subject: Some("POST /api/orders".into()),
        ..above(Measure::Route5xx, 5.0, 20)
    };
    assert_eq!(
        r.words(),
        "Requests answered 5xx on POST /api/orders above 5% over 1 h"
    );
    let r = Rule {
        condition: Condition::Falls,
        window_minutes: 1440,
        ..above(Measure::ActiveUsers, 50.0, 0)
    };
    assert_eq!(
        r.words(),
        "Active users down by more than 50% over 24 h, against the same time a week before"
    );
    let draft = Rule {
        value: None,
        state: State::Draft,
        ..above(Measure::ErrorSessions, 0.0, 0)
    };
    assert!(draft.words().contains("a value to choose"));
}

#[test]
fn time_outside_the_hours_does_not_count() {
    let h = Hours::of(&office());
    // Monday 30 March 2026, 8:05 in Paris: the clocks changed on Sunday.
    // Five minutes today, and 1 h 55 of Friday, in winter time.
    assert_eq!(
        h.since(at("2026-03-30T06:05:00Z"), 7200),
        Some(at("2026-03-27T16:05:00Z"))
    );
    // Later the same day, the two hours are the last two.
    assert_eq!(
        h.since(at("2026-03-30T10:00:00Z"), 7200),
        Some(at("2026-03-30T08:00:00Z"))
    );
    // The autumn change: Monday 26 October 2026, 8:05 in winter time.
    assert_eq!(
        h.since(at("2026-10-26T07:05:00Z"), 7200),
        Some(at("2026-10-23T15:05:00Z"))
    );
    assert!(h.open_at(at("2026-03-28T10:00:00Z")).is_none(), "Saturday");
    assert!(h.open_at(at("2026-03-30T05:59:00Z")).is_none(), "7:59");
    assert!(h.open_at(at("2026-03-30T06:00:00Z")).is_some(), "8:00");
    assert!(h.open_at(at("2026-03-30T17:00:00Z")).is_none(), "19:00");
}

#[test]
fn a_night_goes_past_midnight() {
    let night = Rule {
        from_hour: Some(22),
        to_hour: Some(6),
        days: vec!["fri".into()],
        ..office()
    };
    let h = Hours::of(&night);
    assert_eq!(h.daily_seconds(), 8 * 3600);
    // Saturday 2:00 belongs to Friday's night; Sunday 2:00 to none.
    assert!(h.open_at(at("2026-01-10T01:00:00Z")).is_some());
    assert!(h.open_at(at("2026-01-11T01:00:00Z")).is_none());
}

#[test]
fn every_zone_and_clock_change_gives_ordered_spans() {
    for tz in ["Europe/Paris", "America/Santiago", "Pacific/Apia", "UTC"] {
        let r = Rule {
            from_hour: Some(0),
            to_hour: Some(3),
            days: Vec::new(),
            tz: Some(tz.into()),
            ..office()
        };
        let h = Hours::of(&r);
        let start = Utc.with_ymd_and_hms(2026, 1, 1, 0, 0, 0).unwrap();
        for hour in 0..24 * 366 {
            let t = start + chrono::Duration::hours(hour);
            let since = h.since(t, 7200).unwrap();
            assert!(since < t, "{tz} {t}");
            assert!((t - since).num_seconds() >= 7200, "{tz} {t}");
        }
    }
}

#[test]
fn a_rule_is_checked_before_it_is_stored() {
    assert_eq!(office().validate(), Ok(()));
    let bad = |r: Rule, word: &str| {
        let e = r.normalized().validate().unwrap_err();
        assert!(e.contains(word), "{e}");
    };
    bad(
        Rule {
            tz: None,
            ..office()
        },
        "tz",
    );
    bad(
        Rule {
            tz: Some("Paris'; DROP".into()),
            ..office()
        },
        "tz",
    );
    bad(
        Rule {
            days: vec!["monday".into()],
            ..office()
        },
        "days",
    );
    bad(
        Rule {
            to_hour: None,
            ..office()
        },
        "hours",
    );
    bad(
        Rule {
            value: None,
            ..above(Measure::ErrorSessions, 1.0, 0)
        },
        "value",
    );
    bad(above(Measure::ErrorSessions, 101.0, 0), "percentage");
    bad(above(Measure::Events, f64::NAN, 0), "value");
    bad(above(Measure::Events, 1.0, 10), "min_sample");
    bad(above(Measure::RouteRequests, 1.0, 0), "subject");
    bad(above(Measure::WebVital, 1.0, 0), "subject");
    bad(
        Rule {
            subject: Some("https://api.example.com/x".into()),
            ..above(Measure::DependencyFailures, 1.0, 0)
        },
        "host",
    );
    bad(
        Rule {
            condition: Condition::Nothing,
            value: None,
            ..above(Measure::ErrorSessions, 1.0, 0)
        },
        "nothing",
    );
    bad(
        Rule {
            window_minutes: 700,
            condition: Condition::Above,
            value: Some(1.0),
            ..office()
        },
        "window_minutes",
    );
    // A draft may miss its value: the owner has not chosen yet.
    let draft = Rule {
        state: State::Draft,
        value: None,
        ..above(Measure::ErrorSessions, 1.0, 0)
    };
    assert_eq!(draft.validate(), Ok(()));
    assert!(check_key("no events").is_err());
    assert!(check_key("a:b").is_err());
    assert_eq!(check_key("no-events.2h"), Ok(()));
}

#[test]
fn unknown_fields_and_values_are_refused() {
    assert!(Rule::parse(r#"{"measure":"events","sql":"SELECT 1"}"#).is_none());
    assert!(Rule::parse(r#"{"measure":"anything"}"#).is_none());
    let r = Rule::parse(r#"{"measure":"route_5xx","value":5}"#).unwrap();
    assert_eq!(r.measure, Measure::Route5xx);
    for m in MEASURES {
        let named = serde_json::to_value(m).unwrap();
        assert_eq!(named, m.as_str(), "one name everywhere");
    }
}

#[test]
fn a_target_of_the_map_is_a_rule_someone_can_accept() {
    let of = |name: &str, target: f64| {
        let (measure, condition) = features::of_target(name).unwrap();
        Rule {
            state: State::Active,
            measure,
            condition,
            subject: Some("checkout".into()),
            value: Some(features::rule_value(measure, target)),
            window_minutes: MAX_WINDOW,
            ..Rule::default()
        }
    };
    let all = [
        ("completion", 0.8, "Task completion of checkout below 80%"),
        (
            "error_free_sessions",
            0.995,
            "Sessions without an error on checkout below 99.5%",
        ),
        (
            "lcp_p75_ms",
            2500.0,
            "slowest page of checkout above 2500 ms",
        ),
        ("inp_p75_ms", 200.0, "slowest page of checkout above 200 ms"),
        ("rating", 4.0, "Mean rating of checkout below 4 of 5"),
    ];
    for (name, target, said) in all {
        let r = of(name, target);
        assert_eq!(r.validate(), Ok(()), "{name}");
        assert!(r.words().contains(said), "{}", r.words());
        assert!(r.measure.by_feature());
        let no_feature = Rule { subject: None, ..r };
        assert!(no_feature.validate().is_err());
    }
    assert!(of("rating", 9.0).validate().is_err());
}

#[test]
fn a_sample_under_the_minimum_gives_no_verdict() {
    let r = above(Measure::ErrorSessions, 5.0, 50);
    let got = |value: f64, sample: i64| Got {
        value: Some(value),
        sample,
        note: None,
        unread: false,
    };
    let c = judge(&r, &got(40.0, 10), None);
    assert_eq!(c.outcome, Outcome::SmallSample);
    assert!(c.text.contains("10 sessions"), "{}", c.text);
    assert_eq!(judge(&r, &got(40.0, 50), None).outcome, Outcome::Firing);
    assert_eq!(judge(&r, &got(5.0, 50), None).outcome, Outcome::Ok);
    let c = judge(&r, &got(0.0, 0), None);
    assert_eq!(c.outcome, Outcome::NoData);
    assert_eq!(
        pass::holds(&r, &c),
        None,
        "nothing measured is not a recovery"
    );
    let gone = Rule {
        measure: Measure::SuccessEvent,
        min_sample: 0,
        ..r
    };
    let c = judge(&gone, &Got::default(), None);
    assert_eq!(pass::holds(&gone, &c), Some(false), "its subject is gone");
    // A feature that nobody used says nothing; one that left the map ends it.
    let feature = Rule {
        measure: Measure::Completion,
        subject: Some("checkout".into()),
        ..above(Measure::Completion, 80.0, 10)
    };
    let c = judge(&feature, &Got::default(), None);
    assert_eq!(pass::holds(&feature, &c), None);
    let left = Got {
        note: Some("`checkout` is not in the feature map".into()),
        ..Got::default()
    };
    let c = judge(&feature, &left, None);
    assert_eq!(pass::holds(&feature, &c), Some(false));
}

#[test]
fn a_change_is_measured_against_the_period_named() {
    let r = Rule {
        condition: Condition::Falls,
        ..above(Measure::Events, 50.0, 100)
    };
    let n = |v: i64| Got {
        value: Some(v as f64),
        sample: v,
        note: None,
        unread: false,
    };
    assert_eq!(judge(&r, &n(40), Some(&n(200))).outcome, Outcome::Firing);
    assert_eq!(judge(&r, &n(100), Some(&n(200))).outcome, Outcome::Ok);
    assert_eq!(
        judge(&r, &n(1), Some(&n(20))).outcome,
        Outcome::SmallSample,
        "the sample of a count is the count before"
    );
    let r = Rule { min_sample: 0, ..r };
    assert_eq!(judge(&r, &n(5), Some(&n(0))).outcome, Outcome::NoData);
    // The week before, at the same local time across the clock change.
    let r = Rule {
        tz: Some("Europe/Paris".into()),
        days: vec!["mon".into()],
        ..r
    };
    let (_, base) = slots(&r, at("2026-03-30T10:00:00Z")).unwrap();
    assert_eq!(base.unwrap().to, at("2026-03-23T11:00:00Z"));
}

/// With anonymous users, the numbers of people are averages that are not
/// rounded: a change is made from them as they are, and a level is compared
/// with the whole people shown.
#[test]
fn an_average_of_people_is_rounded_after_its_change() {
    let of = |people: f64| Got {
        value: Some(people / 7.0),
        sample: 1,
        ..Got::default()
    };
    let rises = Rule {
        condition: Condition::Rises,
        ..above(Measure::ActiveUsers, 50.0, 0)
    };
    let c = judge(&rises, &of(11.0), Some(&of(10.0)));
    assert_eq!(c.outcome, Outcome::Ok, "{c:?}");
    assert_eq!((c.value, c.base), (Some(2.0), Some(1.0)));
    assert!(c.text.starts_with("2 now, 1 before (+10%)"), "{}", c.text);
    let c = judge(&rises, &of(16.0), Some(&of(10.0)));
    assert_eq!(c.outcome, Outcome::Firing, "{c:?}");
    // 11 people over 7 days are shown as 2: "above 2" does not hold.
    let more_than_two = above(Measure::ActiveUsers, 2.0, 0);
    assert_eq!(judge(&more_than_two, &of(11.0), None).outcome, Outcome::Ok);
    let more_than_one = above(Measure::ActiveUsers, 1.0, 0);
    let c = judge(&more_than_one, &of(10.0), None);
    assert_eq!((c.outcome, c.text.as_str()), (Outcome::Ok, "1"));
}

#[test]
fn a_window_starts_with_the_hours() {
    let r = Rule {
        condition: Condition::Above,
        value: Some(3.0),
        ..office()
    };
    assert!(
        !watching(&r, at("2026-03-30T07:00:00Z")),
        "9:00, one hour in"
    );
    assert!(
        watching(&r, at("2026-03-30T08:00:00Z")),
        "10:00, two hours in"
    );
    assert!(watching(&office(), at("2026-03-30T06:00:00Z")), "silence");
}

#[test]
fn silence_is_not_read_while_openlens_could_not_hear() {
    let now = 1_000_000;
    let r = office();
    assert!(heard(&r, now, None));
    assert!(!heard(&r, now, Some(now - 3600)), "an hour of two");
    assert!(heard(&r, now, Some(now - 7200)));
    // Down over Friday's last watched hour: Monday at 9:00 only one hour
    // of the two was heard, however long the week-end.
    let ts = |s: &str| at(s).timestamp();
    let friday = Some(ts("2026-03-27T18:10:00Z"));
    assert!(!heard(&r, ts("2026-03-30T07:00:00Z"), friday));
    assert!(heard(&r, ts("2026-03-30T08:00:00Z"), friday));
    let route = Rule {
        measure: Measure::RouteRequests,
        ..r
    };
    assert!(
        !heard(&route, now, Some(now - 7200)),
        "routes are read late"
    );
    assert!(heard(&route, now, Some(now - 7800)));
    let errors = above(Measure::ErrorSessions, 5.0, 0);
    assert!(heard(&errors, now, Some(now)), "errors were heard");
}

#[test]
fn a_pause_ends_by_itself() {
    let r = Rule {
        state: State::Paused,
        paused_until: Some(100),
        ..office()
    };
    assert_eq!(r.state_at(99), State::Paused);
    assert_eq!(r.state_at(100), State::Active);
    let open = Rule {
        paused_until: None,
        ..r
    };
    assert_eq!(open.state_at(i64::MAX), State::Paused);
}
