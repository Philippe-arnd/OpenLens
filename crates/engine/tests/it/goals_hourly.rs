//! The hourly pass over the goals (#1227, D-311) reads the blocks that its
//! KPIs come from and no other. It has the board's numbers, and judges
//! nothing when one of these blocks cannot be read. [`TestHost`] refuses to
//! compute a board: a pass that asks for one fails.

use openlens_engine::commands::Host;
use openlens_engine::commands::goals::{hourly, measured, ranges, snapshot};
use openlens_engine::goals::{self, Goal, Guardrail, KPIS, Spread, Weekly};
use openlens_engine::recurring;
use openlens_featuremap::FeatureMap;
use openlens_meta::Project;
use openlens_meta::subscriptions::SubscriptionChange;

use super::maintenance::TestHost;
use super::*;

const DAY: i64 = 24 * 60;

fn map() -> FeatureMap {
    parse(
        "plans:\n  - key: free\n    match: [free]\n    paid: false\n  - key: pro\n    match: [pro]\n\
         features:\n  - key: search\n    name: Search\n    entry: { routes: ['/search'] }\n    success: paid\n",
    )
    .map
    .unwrap()
}

/// An app where every KPI has a value: twelve people who came six weeks ago
/// and since, a visitor, and a subscription.
pub(super) fn shop() -> (TestHost, Project) {
    let (host, p) = TestHost::new();
    host.set_map(map());
    let mut events: Vec<Event> = Vec::new();
    let mut add = |user: &str, event: &str, mins_ago: i64, props: &str, plan: Option<&str>| {
        let session = format!("{user}-{}", mins_ago / DAY);
        let e = E {
            user,
            role: "member",
            session: &session,
            event,
            mins_ago,
            feature: matches!(event, "$pageview" | "paid" | "$mood").then_some("search"),
            release: if mins_ago > 20 * DAY { "v1" } else { "v2" },
            props,
        };
        let mut e = mk(&e, events.len());
        e.project.clone_from(&p.id);
        e.plan = plan.map(str::to_owned);
        if e.feature.is_some() {
            e.path = Some("/search".into());
        }
        events.push(e);
    };
    for u in 0..12_i64 {
        let user = format!("u{u}");
        for (week, days_ago) in [45, 38, 24, 10, 3, 0].into_iter().enumerate() {
            // Two in three come back each time.
            if week > 1 && (u + days_ago) % 3 == 0 {
                continue;
            }
            let at = days_ago * DAY + 300 - u;
            let plan = if week > 0 && u % 4 == 0 {
                "pro"
            } else {
                "free"
            };
            add(&user, "$identify", at, "{}", Some(plan));
            add(&user, "$pageview", at - 1, "{}", None);
            if u % 2 == 0 {
                add(&user, "$click", at - 4, "{}", None);
            }
            if u % 3 == 0 {
                let paid = r#"{"revenue":12.5,"currency":"EUR"}"#;
                add(&user, "paid", at - 5, paid, None);
            }
            if u % 5 == 0 {
                add(&user, "$error", at - 6, "{}", None);
            }
        }
        for (name, value) in [("LCP", 1800 + 90 * u), ("INP", 90 + 9 * u), ("CLS", u % 2)] {
            let vital = format!(r#"{{"$name":"{name}","$value":{value},"$rating":"good"}}"#);
            add(&user, "$vital", DAY + 200 - u, &vital, None);
        }
        let mood = format!(r#"{{"$level":{}}}"#, 1 + u % 3);
        add(&user, "$mood", 2 * DAY + u, &mood, None);
    }
    add("visitor", "$pageview", 4 * DAY, "{}", None);
    let (mut w, _) = Writer::open(host.data_dir(), FlushPolicy::default()).unwrap();
    w.append(&events).unwrap();
    w.flush().unwrap();
    let paying = SubscriptionChange {
        subscription: "sub-1".into(),
        at: (Utc::now() - Duration::days(40)).timestamp_millis(),
        account: "acme".into(),
        plan: Some("pro".into()),
        amount: 49.0,
        currency: "EUR".into(),
        months: 1,
        status: "active".into(),
        seats: None,
    };
    host.meta()
        .record_subscription(&p.id, "production", &paying)
        .unwrap();
    (host, p)
}

/// A goal on `kpi`, out of reach either way, with these guardrails.
pub(super) fn goal(kpi: &str, guardrails: Vec<Guardrail>) -> Goal {
    let day = |ahead: i64| (Utc::now() + Duration::days(ahead)).format("%Y-%m-%d");
    let (_, up, _) = goals::kpi_info(kpi);
    Goal {
        id: kpi.to_owned(),
        kpi: kpi.to_owned(),
        target: if up { 1e9 } else { -1.0 },
        up,
        deadline: day(60).to_string(),
        owner: String::new(),
        baseline: 0.0,
        created: day(-30).to_string(),
        guardrails,
        releases: None,
        releases_from: None,
        ended: None,
    }
}

pub(super) fn set(host: &TestHost, p: &Project, all: &[Goal]) {
    let json = serde_json::to_string(all).unwrap();
    host.meta()
        .set_project_setting(&p.id, "goals", &json)
        .unwrap();
}

/// Every KPI a goal can target on [`shop`].
fn kpis() -> Vec<String> {
    let of_features = [
        "success:search",
        "feature_adoption:search",
        "not_great:search",
    ];
    let all = KPIS.iter().map(|k| k.0).chain(of_features);
    all.map(str::to_owned).collect()
}

/// What the Goals page reads: the whole board, and every week.
async fn whole(host: &TestHost, p: &Project) -> (openlens_engine::FullBoard, Weekly) {
    let (f, map) = (Filters::default(), map());
    let b = board(host.query(), &p.id, &f, Some((&map, 1)))
        .await
        .unwrap();
    let mut w = goals::weekly(host.query(), &p.id, Some(&map), &f)
        .await
        .unwrap();
    let paid = host.meta().subscriptions(&p.id, "production").unwrap();
    w.recurring = recurring::weeks(&paid, None, Utc::now());
    (b, w)
}

fn near(a: Option<f64>, b: Option<f64>) -> bool {
    matches!((a, b), (Some(a), Some(b)) if (a - b).abs() < 1e-6)
}

/// Every KPI, read alone, has the value and the status that the whole board
/// gives it. One that this pass does not know how to read would have none.
#[tokio::test]
async fn every_kpi_read_alone_is_the_one_of_the_board() {
    let (host, p) = shop();
    let (b, w) = whole(&host, &p).await;
    let today = Utc::now().date_naive();
    for kpi in kpis() {
        let g = goal(&kpi, Vec::new());
        set(&host, &p, std::slice::from_ref(&g));
        hourly(&host, &p).await.unwrap();
        let (rows, suggestion) = measured(host.meta(), &p.id).unwrap();
        let [(id, now, status)] = rows.as_slice() else {
            panic!("{kpi}: {rows:?}");
        };
        let (want, series) = goals::kpi_values_with(&b, &w, &kpi);
        assert!(want.is_some(), "{kpi}: no value to compare in this app");
        assert!(near(*now, want), "{kpi}: {now:?}, the board has {want:?}");
        assert_eq!(id, &kpi);
        let (st, _) = goals::status(&g, want, &series, today);
        assert_eq!(status, st.label(), "{kpi}");
        assert!(suggestion.is_none(), "it has a goal already");
        // Its range too (D-376): a share has one, which holds its value.
        let behind = ranges(host.meta(), &p.id).unwrap()[&kpi];
        assert_eq!(behind, goals::behind(&b, &w, &kpi), "{kpi}");
        let (_, _, share) = goals::kpi_info(&kpi);
        match behind.spread {
            Spread::Range(r) => {
                assert!(share, "{kpi}: a range is a share's");
                assert!(
                    want.is_some_and(|v| r.low <= v && v <= r.high),
                    "{kpi}: {r:?}"
                );
            }
            Spread::Exact => {
                assert!(
                    ["dau", "mau", "active_people"].contains(&kpi.as_str()),
                    "{kpi}"
                );
            }
            Spread::Unknown => assert!(!share, "{kpi}: a share without its range"),
        }
    }
}

/// All together, as goals and as guardrails: a value does not depend on
/// what else is read.
#[tokio::test]
async fn the_kpis_of_goals_and_guardrails_are_read_together() {
    let (host, p) = shop();
    let (b, w) = whole(&host, &p).await;
    let guards = |kpis: &[String]| -> Vec<Guardrail> {
        let of = |kpi: &String| Guardrail {
            kpi: kpi.clone(),
            limit: 1e9,
            up: true,
        };
        kpis.iter().map(of).collect()
    };
    let all = kpis();
    set(
        &host,
        &p,
        &[goal("dau", guards(&all)), goal("lcp_p75", Vec::new())],
    );
    let checks = hourly(&host, &p).await.unwrap();
    assert_eq!(checks.len(), all.len(), "each has a value");
    assert!(checks.iter().all(|c| c.breached), "under a limit of 1e9");
    let (rows, _) = measured(host.meta(), &p.id).unwrap();
    for (kpi, now, _) in rows {
        let (want, _) = goals::kpi_values_with(&b, &w, &kpi);
        assert!(near(now, want), "{kpi}: {now:?}, the board has {want:?}");
    }
}

/// Without a goal, the target suggested is the one of the Goals page.
#[tokio::test]
async fn the_target_suggested_without_a_goal_is_the_boards() {
    let (host, p) = shop();
    let (b, w) = whole(&host, &p).await;
    let checks = hourly(&host, &p).await.unwrap();
    assert!(checks.is_empty());
    let (rows, suggestion) = measured(host.meta(), &p.id).unwrap();
    let s = suggestion.unwrap();
    assert!(rows.is_empty());
    let (now, series) = goals::kpi_values_with(&b, &w, KPIS[0].0);
    let (_, up, share) = goals::kpi_info(&s.kpi);
    let (_, target) = goals::suggest(now.unwrap(), &series, up, share);
    assert_eq!(s.kpi, KPIS[0].0, "the first that the page offers");
    assert!(!series.is_empty() && near(Some(s.current), now));
    assert!(near(Some(s.target), Some(target)), "{s:?} {target}");
}

/// D-269: a block that a goal needs and that cannot be read stops the pass,
/// which leaves the last values as they were. A block that no goal needs is
/// not read, so it cannot.
#[tokio::test]
async fn a_pass_judges_nothing_without_a_block_it_needs() {
    /// A piece of SQL that only the block of the KPI has.
    const BLOCKS: [(&str, &str); 5] = [
        ("dau", "AS dau, "),
        (
            "lcp_p75",
            "approx_percentile_cont(v, 0.75) AS p75, count(*) AS samples",
        ),
        ("signup_rate", "s AS (SELECT person, COALESCE(signed_up"),
        (
            "paid_conversion",
            "SELECT plan, count(DISTINCT distinct_id) AS users",
        ),
        ("churn", "ELSE 0 END) AS at_start, "),
    ];
    for (kpi, sql) in BLOCKS {
        let (mut host, p) = shop();
        host.fail_queries(&[sql]);
        set(&host, &p, &[goal(kpi, Vec::new())]);
        assert!(hourly(&host, &p).await.is_err(), "{kpi}");
        let (_, lines) = snapshot(host.meta(), &p.id).unwrap();
        assert!(lines.is_empty(), "{kpi}: nothing is said of it");
        for (other, _) in BLOCKS.iter().filter(|(k, _)| *k != kpi) {
            set(&host, &p, &[goal(other, Vec::new())]);
            hourly(&host, &p).await.unwrap();
            let (rows, _) = measured(host.meta(), &p.id).unwrap();
            assert!(rows[0].1.is_some(), "{other} without {kpi}: {rows:?}");
        }
    }
}
