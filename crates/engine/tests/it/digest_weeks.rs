//! A digest of a calendar week (#1444): the same numbers whenever it is
//! read, and what is missing from it named.

use chrono::{DateTime, Datelike, Duration, Utc};
use openlens_engine::commands::Host;
use openlens_engine::digest_week::add_week;
use openlens_engine::{Digest, Measure, Week, digest, digest_markdown};
use openlens_event::Event;
use openlens_query::DayFeatures;

use super::maintenance::TestHost;
use super::page_map::{at, store};

/// The Monday of this week.
fn monday() -> DateTime<Utc> {
    let today = Utc::now().date_naive();
    let monday = today - Duration::days(i64::from(today.weekday().num_days_from_monday()));
    monday.and_time(chrono::NaiveTime::MIN).and_utc()
}

/// 30 people a day in the week that started 14 days before this one's
/// Monday, a third of them with an error, and 20 a day the week before, a
/// tenth of them with one. Everybody's page was fast, but on the first day.
fn two_weeks(project: &str) -> Vec<Event> {
    let since = (Utc::now().date_naive() - monday().date_naive()).num_days();
    let mut all = Vec::new();
    for day in 0..14_i64 {
        let (people, failed) = if day < 7 { (20, 2) } else { (30, 10) };
        let ago = since + 21 - day;
        for i in 0..people {
            let who = format!("u{i}");
            all.push(at(project, ago, 0, &who, "$pageview", "{}".into()));
            if i < failed {
                let props = r#"{"$message":"boom"}"#.into();
                all.push(at(project, ago, 1, &who, "$error", props));
            }
            let paint = if day == 0 { 9000 } else { 900 };
            let props = format!(r#"{{"$name":"LCP","$value":{paint},"$rating":"good"}}"#);
            all.push(at(project, ago, 2, &who, "$vital", props));
        }
    }
    all
}

async fn read(h: &TestHost, project: &str, week: &Week) -> Digest {
    let map = h.feature_map(project).await;
    let map = map.as_ref().map(|(m, v)| (m, *v));
    let mut d = digest(h.query(), project, map, week).await.unwrap();
    add_week(h, project, &mut d).await;
    d
}

fn of<'a>(d: &'a Digest, kpi: &str) -> &'a Measure {
    d.measures.iter().find(|m| m.kpi == kpi).unwrap()
}

/// Read on its Monday and on the Wednesday, from the events and from the
/// daily tables, a closed week says the same.
#[tokio::test]
async fn a_closed_week_never_changes() {
    let (h, p) = TestHost::new();
    store(&h, &two_weeks(&p.id));
    let on_monday = Week::last_full(monday() - Duration::days(7) + Duration::hours(7));
    let on_wednesday = Week::last_full(monday() - Duration::days(5) + Duration::hours(15));
    let first = read(&h, &p.id, &on_monday).await;
    assert_eq!((first.users.now, first.users.before), (30, 20));
    let errors = of(&first, "error_rate");
    assert_eq!((errors.of, errors.of_before), (Some(210), Some(140)));
    assert!((errors.now.unwrap() - 1.0 / 3.0).abs() < 1e-9, "{errors:?}");
    assert_eq!(errors.clear, Some(true), "{errors:?}");
    let fast = of(&first, "performance");
    assert_eq!(fast.now, Some(1.0), "{fast:?}");
    assert_eq!(fast.of_before, Some(140), "{fast:?}");
    assert!(first.unread.is_empty(), "{:?}", first.unread);
    assert!(first.story.len() == 2, "{:?}", first.story);

    h.roll_up(&p.id, &DayFeatures::default()).await;
    let later = read(&h, &p.id, &on_wednesday).await;
    assert_eq!(first.measures, later.measures);
    assert_eq!(first.story, later.story);
    assert_eq!(first.sessions.now, later.sessions.now);
    assert_eq!(first.vitals, later.vitals);
}

/// A flag changed by hand and one changed from Ask are named with what they
/// are now, never with what they were.
#[tokio::test]
async fn the_flags_of_the_week_come_from_the_audit_log() {
    let (h, p) = TestHost::new();
    store(&h, &[at(&p.id, 0, 0, "u1", "$pageview", "{}".into())]);
    let meta = h.meta();
    for key in ["beta", "new-pay"] {
        let json = format!(r#"{{"key":"{key}","enabled":true,"rollout":50,"users":[]}}"#);
        meta.save_flag(&p.id, key, &json).unwrap();
    }
    let audit = |action, detail| meta.audit("someone", Some(&p.id), action, detail).unwrap();
    audit("flag.save", "beta");
    audit("ask.apply", "Flag new-pay: on → on, rollout 10% → 50%");
    audit("ask.apply", "Goal set.");
    let week = Week::latest(h.query(), &p.id).await.unwrap();
    let mut d = read(&h, &p.id, &week).await;
    let keys = |d: &Digest| -> Vec<String> {
        let flags = d.rollouts.iter().flatten();
        flags.map(|f| f.flag.clone()).collect()
    };
    assert_eq!(keys(&d), ["beta", "new-pay"]);
    assert_eq!(d.alerts_open.as_deref(), Some(&[][..]));
    assert!(d.story.last().unwrap().contains("2 flags changed"));
    let md = digest_markdown("Shop", "https://x", &d);
    assert!(
        md.contains("- **new-pay:** changed, on for 50% now"),
        "{md}"
    );
    assert!(!md.contains("10%"), "{md}");
    // A share link has neither.
    d.for_share();
    let md = digest_markdown("Shop", "https://x", &d);
    assert!(!md.contains("new-pay") && !md.contains("flags"), "{md}");

    // The log cannot be read: unread, which is not a week without changes.
    meta.lose_table_for_tests("audit").unwrap();
    let d = read(&h, &p.id, &week).await;
    assert!(d.rollouts.is_none());
    assert!(d.unread.iter().any(|u| u == "the flags changed"));
    assert!(!d.story.iter().any(|s| s.contains("flag")), "{:?}", d.story);
    let md = digest_markdown("Shop", "https://x", &d);
    assert!(md.contains("Could not be read now: "), "{md}");
}

/// A past week keeps its numbers, and says what it cannot give.
#[tokio::test]
async fn a_past_week_leaves_out_what_exists_only_now() {
    let (h, p) = TestHost::new();
    store(&h, &two_weeks(&p.id));
    let asked = (monday() - Duration::days(14)).date_naive().to_string();
    let week = Week::asked(&asked).unwrap();
    assert!(week.past());
    let d = read(&h, &p.id, &week).await;
    assert_eq!(d.users.now, 30);
    assert_eq!(of(&d, "error_rate").of, Some(210));
    assert!(d.alerts_open.is_none() && d.decisions.is_none() && d.accounts.is_none());
    assert!(d.unread.is_empty(), "{:?}", d.unread);
    let md = digest_markdown("Shop", "https://x", &d);
    assert!(md.contains(&asked), "{md}");
    assert!(
        md.contains("not kept for a past week: the decisions waiting"),
        "{md}"
    );
    assert!(!md.contains("Not analysed yet"), "{md}");
}
