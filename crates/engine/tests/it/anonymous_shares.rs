//! The shares that a page shows beside numbers of people, in an app with
//! anonymous users (#1234, D-322): the engine makes each one from the days,
//! before their average is rounded to whole people.

use chrono::{Duration, Utc};
use openlens_engine::rules::replay::replay;
use openlens_engine::{
    Filters, History, Touch, Week, Window, acquisition, audience, board, digest, digest_markdown,
    digest_week, feature_context, never_linked, releases, role_matrix,
};
use openlens_event::Event;

use super::alert_rules::{set, tick, view};
use super::anonymous_users::{USER, VISITOR, four_a_day, host, id, shop};
use super::lifecycle::ev;
use super::users_rule::{Kind, map};

/// Anonymous users who saw one page each: as many as `days` says of today, of
/// yesterday, and so on. Two seconds before the whole days: a board is read at
/// a whole second (`period::clock`), which can be before the events were made,
/// and somebody of 7 days ago would then be in the last 7 days.
fn came(days: &[usize]) -> Vec<Event> {
    let mut evs = Vec::new();
    for (day, people) in (0i64..).zip(days) {
        for _ in 0..*people {
            let who = id(USER, evs.len() as i64);
            let session = format!("s-{who}");
            let mut e = ev(&who, "$pageview", &session, day * 1_440, "/", "{}");
            e.timestamp -= Duration::seconds(2);
            e.received_at = e.timestamp;
            evs.push(e);
        }
    }
    evs
}

/// 10 users a week then 11 are 1 and 2 of an average day, once rounded: 10%
/// more, and not twice as many. The same in the digest, in its text and on
/// the board, for the app and for a feature. Without the mode, they are 10 and
/// 11.
#[tokio::test]
async fn a_change_is_made_before_the_averages_are_rounded() {
    let mut evs = came(&[2, 2, 2, 2, 1, 1, 1, 2, 2, 2, 1, 1, 1, 1]);
    for e in &mut evs {
        e.path = Some("/search".into());
    }
    let in_the_mode = host(&evs).await;
    let (_dir, without) = super::lifecycle::store(&evs);
    let on_a_window = Filters {
        window: Window::Rolling,
        ..Filters::default()
    };
    for (q, now, before, daily) in [(&in_the_mode.query, 2, 1, true), (&without, 11, 10, false)] {
        let d = digest(q, "p", None, &Week::default()).await.unwrap();
        for x in [&d.users, &d.visitors] {
            assert_eq!((x.now, x.before), (now, before));
            assert_eq!(x.change.is_some(), daily, "{x:?}");
            assert!((x.change().unwrap() - 0.1).abs() < 1e-9, "{x:?}");
        }
        let md = digest_markdown("Shop", "https://x", &d);
        let a_day = if daily { " a day" } else { "" };
        for label in ["Active people", "All visitors"] {
            let line =
                format!("- **{label}{a_day}:** {now} ↗ +10% vs the week before ({before})\n");
            assert!(md.contains(&line), "{line}{md}");
        }
        let first = digest_week::story(&d).remove(0);
        assert!(
            first.ends_with(", 10% more than the week before."),
            "{first}"
        );

        let m = map();
        let b = board(q, "p", &on_a_window, Some((&m, 1))).await.unwrap();
        let w = b.window.as_ref().unwrap();
        assert_eq!(
            (w.current.users, w.previous.as_ref().unwrap().users),
            (now, before)
        );
        assert_eq!(w.users_change.is_some(), daily);
        assert!(w.users_change.is_none_or(|c| (c - 0.1).abs() < 1e-9));
        let search = &b.curves.as_ref().unwrap().features[0];
        assert_eq!((search.now, search.before), (now, before), "{search:?}");
        assert_eq!(search.change.is_some(), daily, "{search:?}");
        assert!(search.change.is_none_or(|c| (c - 0.1).abs() < 1e-9));
    }
}

/// 4 people a day for ten days, one of whom came from Germany, once: 1 visitor
/// in 40, and not 1 of the 4 of an average day.
#[tokio::test]
async fn the_audience_keeps_the_counts_its_shares_are_made_from() {
    let mut evs = came(&[4; 10]);
    for (i, e) in evs.iter_mut().enumerate() {
        let country = if i == 0 { "DE" } else { "FR" };
        e.properties = format!(r#"{{"$country":"{country}","$device":"desktop"}}"#);
    }
    let rows = |fr: i64, de: i64| vec![("FR".to_owned(), fr), ("DE".to_owned(), de)];
    let on_a_desktop = |n: i64| vec![("desktop".to_owned(), n)];
    let in_the_mode = host(&evs).await;
    let f = Filters::default();
    let a = audience(&in_the_mode.query, "p", None, &f).await.unwrap();
    assert_eq!((a.all_visitors, a.users), (4, 4), "of an average day");
    assert_eq!((&a.countries, &a.devices), (&rows(4, 1), &on_a_desktop(4)));
    let days = a.counted();
    assert_eq!((days.all_visitors, days.users), (40, 40));
    assert_eq!(
        (&days.countries, &days.devices),
        (&rows(39, 1), &on_a_desktop(40))
    );
    // Without the mode, the shares are made from the numbers shown.
    let (_dir, without) = super::lifecycle::store(&evs);
    let a = audience(&without, "p", None, &f).await.unwrap();
    assert!(a.days.is_none());
    assert_eq!(a.counted().countries, rows(39, 1));
}

/// Three channels that each brought a visitor on half of the days: half a
/// visitor a day each, shown as 1, and 2 in all.
#[tokio::test]
async fn the_visitors_never_linked_are_added_up_before_the_rounding() {
    let mut evs = came(&[2, 1, 2, 1, 2, 1, 2, 1, 2, 1]);
    let channels = ["search", "email", "social"];
    for (n, e) in (0i64..).zip(evs.iter_mut()) {
        e.distinct_id = id(VISITOR, n);
        e.properties = format!(r#"{{"$channel":"{}"}}"#, channels[n as usize % 3]);
    }
    // Somebody signed in, so that a visitor is not a user without the mode.
    evs.push(ev("user-0", "$identify", "s-user-0", 1, "/", "{}"));
    let in_the_mode = host(&evs).await;
    let (_dir, without) = super::lifecycle::store(&evs);
    for (q, each, all) in [(&in_the_mode.query, 1, 2), (&without, 5, 15)] {
        let rows = acquisition(q, "p", None, &Filters::default(), "channel", Touch::First)
            .await
            .unwrap();
        assert_eq!(rows.len(), 3, "{rows:?}");
        assert!(rows.iter().all(|r| r.visitors == each), "{rows:?}");
        assert_eq!(never_linked(&rows), all, "{rows:?}");
    }
}

/// 4 visitors a day for ten days came to the board's Visitors block by one
/// channel: 4 of an average day, as the note of the board says, and not 40. One
/// of them came every day in detail, and signed up: 1 in 40, and not 1 in 4.
#[tokio::test]
async fn the_visitors_of_the_board_are_those_of_an_average_day() {
    let mut evs = came(&[4; 10]);
    for (n, e) in (0i64..).zip(evs.iter_mut()) {
        e.distinct_id = if n % 4 == 0 {
            "a-lasting".to_owned()
        } else {
            id(VISITOR, n)
        };
        e.properties = r#"{"$channel":"search"}"#.into();
    }
    let told = r#"{"$anon_distinct_id":"a-lasting"}"#;
    evs.push(ev("user-0", "$identify", "s-signup", 1, "/", told));
    let in_the_mode = host(&evs).await;
    let (_dir, without) = super::lifecycle::store(&evs);
    for (q, visitors, rate, daily) in [
        (&in_the_mode.query, 4, 1.0 / 40.0, true),
        (&without, 31, 1.0 / 31.0, false),
    ] {
        let b = board(q, "p", &Filters::default(), None).await.unwrap();
        let v = b.aside.visitors.as_ref().unwrap();
        assert_eq!(v.sessions, 40, "{v:?}");
        for rows in [&v.channels, &v.pages] {
            let [row] = rows.as_slice() else {
                panic!("one row: {rows:?}");
            };
            assert_eq!((row.visitors, row.signed_up), (visitors, 1), "{row:?}");
            assert!((row.signup_rate() - rate).abs() < 1e-9, "{row:?}");
            assert_eq!(row.signup_rate.is_some(), daily, "{row:?}");
        }
    }
}

/// A rule on a rise of 50% does not fire on 10%, live and replayed: 10 users a
/// week then 11 are 1 and 2 of an average day, and not twice as many. One on 5%
/// does. The users of the day before make the two weeks whole ones.
#[tokio::test]
async fn a_rule_on_a_change_reads_it_before_the_averages_are_rounded() {
    let evs = came(&[2, 2, 2, 2, 1, 1, 1, 2, 2, 2, 1, 1, 1, 1, 1]);
    let (h, p) = shop(&evs, true).await;
    let now = Utc::now();
    for (rise, times) in [(50, 0), (5, 1)] {
        let fields = serde_json::json!({"measure": "active_users", "condition": "rises",
            "value": rise, "window_minutes": 10_080, "min_sample": 0});
        set(&h, &p, "users", fields.clone()).await.unwrap();
        tick(&h, &p, now).await;
        let check = view(&h, &p, "users").await.check.unwrap();
        assert_eq!((check.value, check.base), (Some(2.0), Some(1.0)));
        assert!(check.text.contains("2 now, 1 before (+10%)"), "{check:?}");
        let rule = serde_json::from_value(fields).unwrap();
        let r = replay(&h, &p, &rule, chrono_tz::UTC, now).await;
        assert!(r.read && r.checked > 0, "{r:?}");
        assert_eq!(r.times, times, "{r:?}");
    }
}

/// *Who uses what*: one of 4 people used search on one day of ten, which is
/// 1 user in 40 of a day and not 1 in 4.
#[tokio::test]
async fn who_uses_what_makes_its_shares_from_the_days() {
    let evs = four_a_day(|day| Kind {
        came: 4,
        used: usize::from(day == 0),
        done: 0,
    });
    let host = host(&evs).await;
    let x = role_matrix(&host.query, "p", &map(), Some(1), &Filters::default())
        .await
        .unwrap();
    let (role, feature) = ("member".to_owned(), "search".to_owned());
    assert_eq!(x.roles[0].users, 4, "of an average day");
    assert_eq!(x.cells, vec![(role.clone(), feature.clone(), 1)]);
    assert_eq!(x.shares, vec![(role, feature, 0.025)]);
}

/// A flag that one of the 4 users of search had on, on one day of ten.
#[tokio::test]
async fn a_flag_makes_its_share_of_the_users_from_the_days() {
    let mut evs = four_a_day(|_| Kind {
        came: 4,
        used: 4,
        done: 0,
    });
    let one = evs.iter().find(|e| e.event == "$click").unwrap();
    let one = one.distinct_id.clone();
    for e in evs.iter_mut().filter(|e| e.distinct_id == one) {
        e.flags = Some("beta".into());
    }
    let host = host(&evs).await;
    let (q, f) = (&host.query, Filters::default());
    let ctx = feature_context(q, "p", &map(), &History::default(), &f, "search")
        .await
        .unwrap()
        .unwrap();
    assert_eq!(ctx.health.unwrap().users, 4, "of an average day");
    assert_eq!((ctx.flags[0].users, ctx.flags[0].share), (1, Some(0.025)));
}

/// Of the 4 users a day who start a search, one finishes, on one day of ten:
/// 1 in 40, in the comparisons and in the funnel, not 1 in 4.
#[tokio::test]
async fn a_comparison_makes_its_shares_from_the_days() {
    let evs = four_a_day(|day| Kind {
        came: 4,
        used: 4,
        done: usize::from(day == 0),
    });
    let host = host(&evs).await;
    let mut m = map();
    m.features[0].steps = vec!["$click".into()];
    let b = board(&host.query, "p", &Filters::default(), Some((&m, 1)))
        .await
        .unwrap();
    let steps = &b.detail.funnels[0].steps;
    assert_eq!((steps[0].users, steps[1].users), (4, 1), "{steps:?}");
    let all = b.comparisons();
    for (kind, subject) in [("finish", "search"), ("funnel_step", "search:search_done")] {
        let c = all.iter().find(|c| c.kind == kind && c.subject == subject);
        let c = c.unwrap();
        assert_eq!(c.a.n, 40, "{c:?}");
        assert!((c.a.value - 0.025).abs() < 1e-9, "{c:?}");
    }
}

/// The share of a release is that of the last UTC day, whatever the zone of
/// the reader: the six people of v2 who stayed past midnight UTC have two ids,
/// and are one person each on a day of UTC only.
#[tokio::test]
async fn the_share_of_a_release_is_the_same_in_every_zone() {
    let midnight = Utc::now().date_naive() - Duration::days(1);
    let midnight = midnight.and_hms_opt(0, 0, 0).unwrap().and_utc();
    let mut evs = Vec::new();
    for (release, people, hours) in [("v1", 10, -12), ("v2", 6, -1), ("v2", 6, 1), ("v1", 4, 1)] {
        for _ in 0..people {
            let who = id(USER, evs.len() as i64);
            let mut e = ev(&who, "$pageview", &format!("s-{who}"), 0, "/", "{}");
            e.release = Some(release.into());
            e.timestamp = midnight + Duration::hours(hours);
            e.received_at = e.timestamp;
            evs.push(e);
        }
    }
    let host = host(&evs).await;
    // At UTC+14 all of them came on one day.
    for zone in ["UTC", "Pacific/Kiritimati"] {
        let r = releases::releases(&host.query, "p", zone, None, &[], &[])
            .await
            .unwrap();
        let v2 = r.releases.iter().find(|x| x.release == "v2").unwrap();
        assert!((v2.share - 0.6).abs() < 1e-9, "{zone}: {v2:?}");
    }
}

/// What someone used on another day is not known for an anonymous user, so a
/// feature that requires another one has no finding while everybody is
/// anonymous (D-340). The same people measured in detail have one.
/// `a_step_done_once_is_not_skipped_by_who_came_back` has both kinds.
#[tokio::test]
async fn a_required_feature_has_no_finding_when_nobody_can_be_followed() {
    let evs = four_a_day(|_| Kind {
        came: 4,
        used: 4,
        done: 0,
    });
    let in_the_mode = host(&evs).await;
    let (_dir, without) = super::lifecycle::store(&evs);
    let mut m = map();
    m.features[0].requires = vec!["export".into()];
    for (q, said) in [
        (&in_the_mode.query, None),
        (&without, Some("40 of 40 users")),
    ] {
        let h = openlens_engine::map_health(q, "p", &m, &Filters::default())
            .await
            .unwrap();
        let of_ladder = h.ladder.iter().map(|r| (r.from_users, r.skipped));
        let of_ladder: Vec<_> = of_ladder.collect();
        let f = h.findings.iter().find(|f| f.kind == "requires");
        assert_eq!(f.is_some(), said.is_some(), "{f:?}");
        if let (Some(f), Some(said)) = (f, said) {
            assert!(f.evidence.starts_with(said), "{f:?}");
            assert!(f.evidence.ends_with("in the same 30 days"), "{f:?}");
        } else {
            assert_eq!(of_ladder, [(0, 0)], "nobody is in the ladder");
        }
    }
}
