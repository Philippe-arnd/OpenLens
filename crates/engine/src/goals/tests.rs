use super::*;
use crate::Filters;
use std::collections::BTreeSet;

fn s(v: &[(&str, f64)]) -> Vec<(String, f64)> {
    v.iter().map(|(d, x)| ((*d).to_owned(), *x)).collect()
}

/// The label says the same as the key, for every KPI a goal can have.
#[test]
fn a_label_says_whether_its_kpi_is_a_share() {
    let of_features = [
        "success:checkout",
        "feature_adoption:checkout",
        "not_great:checkout",
    ];
    for kpi in KPIS.iter().map(|k| k.0).chain(of_features) {
        let (label, _, share) = kpi_info(kpi);
        assert_eq!(label_is_share(&label), share, "{label}");
    }
    assert!(!label_is_share("A KPI of an older version"));
    // An objective closed before 0.21 keeps the name of its time (#1307).
    assert!(label_is_share("Task completion"));
}

#[test]
fn suggests_a_reachable_step() {
    // Errors (down is better): baseline = median of the last 3 = 0.10;
    // the step to 0.09 is closer than the best release seen (0.08).
    let (base, t) = suggest(
        0.12,
        &s(&[
            ("2026-01-01", 0.08),
            ("2026-02-01", 0.10),
            ("2026-03-01", 0.11),
            ("2026-04-01", 0.10),
        ]),
        false,
        true,
    );
    assert!((base - 0.10).abs() < 1e-9);
    assert!((t - 0.09).abs() < 1e-9);
    // Up: best seen 52 is closer than +10% (55) from 50.
    let (_, t) = suggest(
        50.0,
        &s(&[
            ("2026-01-01", 52.0),
            ("2026-02-01", 50.0),
            ("2026-03-01", 49.0),
            ("2026-04-01", 50.0),
        ]),
        true,
        false,
    );
    assert!((t - 52.0).abs() < 1e-9);
    // No history: +10% of the current value.
    assert!((suggest(0.5, &[], true, true).1 - 0.55).abs() < 1e-9);
}

#[test]
fn projects_the_trend_to_the_deadline() {
    let today = NaiveDate::from_ymd_opt(2026, 4, 1).unwrap_or_default();
    let g = Goal {
        id: "g".into(),
        kpi: "error_rate".into(),
        target: 0.05,
        up: false,
        deadline: "2026-06-01".into(),
        owner: String::new(),
        baseline: 0.12,
        created: "2026-03-01".into(),
        guardrails: Vec::new(),
        releases: None,
        releases_from: None,
        ended: None,
    };
    // Falling 0.02 a month: near 0.02 by June, past the target.
    let falling = s(&[
        ("2026-01-01", 0.12),
        ("2026-02-01", 0.10),
        ("2026-03-01", 0.08),
    ]);
    let (st, at) = status(&g, Some(0.08), &falling, today);
    assert_eq!(st, Status::Open);
    assert!(at.is_some_and(|v| v < g.target), "{at:?}");
    // Flat at 0.08: the line stays there, and no word is put on it.
    let flat = s(&[
        ("2026-01-01", 0.08),
        ("2026-02-01", 0.08),
        ("2026-03-01", 0.08),
    ]);
    let (st, at) = status(&g, Some(0.08), &flat, today);
    assert_eq!(st, Status::Open);
    assert!(at.is_some_and(|v| (v - 0.08).abs() < 1e-9), "{at:?}");
    // Two points give no projection; reached and missed are facts.
    assert_eq!(
        status(&g, Some(0.08), &flat[..2], today),
        (Status::Open, None)
    );
    assert_eq!(status(&g, Some(0.04), &flat, today).0, Status::Reached);
    let late = NaiveDate::from_ymd_opt(2026, 6, 2).unwrap_or_default();
    assert_eq!(status(&g, Some(0.08), &flat, late).0, Status::Missed);
    assert_eq!(status(&g, Some(0.05), &flat, late).0, Status::Reached);
    assert_eq!(status(&g, None, &flat, late).0, Status::NotMeasured);
}

#[test]
fn guardrails_breach_when_worse_than_the_limit() {
    let g = Guardrail {
        kpi: "bounce_rate".into(),
        limit: Guardrail::suggested(0.10, false, true),
        up: false,
    };
    assert!(
        (g.limit - 0.11).abs() < 1e-9,
        "a share moves by a point at least"
    );
    assert!(g.breached(0.12) && !g.breached(0.10));
    let up = Guardrail {
        kpi: "dau".into(),
        limit: Guardrail::suggested(200.0, true, false),
        up: true,
    };
    assert!((up.limit - 190.0).abs() < 1e-9);
    assert!(up.breached(180.0) && !up.breached(195.0));
}

#[test]
fn objectives_take_their_worst_key_result() {
    assert_eq!(
        objective_status(&[Status::Reached, Status::Missed, Status::Open]),
        Status::Missed
    );
    assert_eq!(objective_status(&[]), Status::NotMeasured);
}

#[test]
fn deadlines_in_releases_use_the_median_gap() {
    let today = NaiveDate::from_ymd_opt(2026, 11, 23).unwrap_or_default();
    let firsts: Vec<String> = [
        "2026-10-01T10:00:00Z",
        "2026-10-15",
        "2026-10-29",
        "2026-11-26",
    ]
    .iter()
    .map(|s| (*s).to_owned())
    .collect();
    // Gaps 14, 14, 28: median 14 → 3 releases = 42 days.
    assert_eq!(
        deadline_in_releases(&firsts, 3, today),
        NaiveDate::from_ymd_opt(2027, 1, 4)
    );
    assert_eq!(deadline_in_releases(&firsts[..1], 3, today), None);
}

/// DAU, MAU and stickiness as they are defined, on (user, day) pairs:
/// what the counts made in SQL must give.
fn by_hand(pairs: &[(String, NaiveDate)], today: NaiveDate) -> [Vec<(String, f64)>; 3] {
    let distinct = |from: NaiveDate, to: NaiveDate| {
        let of: BTreeSet<&str> = pairs
            .iter()
            .filter(|(_, d)| (from..=to).contains(d))
            .map(|(u, _)| u.as_str())
            .collect();
        of.len() as f64
    };
    let day = chrono::Duration::days;
    let mut out = [Vec::new(), Vec::new(), Vec::new()];
    for back in (0..12).rev() {
        let wk = monday(today) - day(7 * back);
        let month = distinct(wk - day(21), wk + day(6));
        if month == 0.0 {
            continue;
        }
        let days: Vec<NaiveDate> = (0..7).map(|i| wk + day(i)).collect();
        let past: Vec<f64> = days
            .iter()
            .filter(|d| **d <= today)
            .map(|d| distinct(*d, *d))
            .collect();
        let dau = past.iter().sum::<f64>() / past.len() as f64;
        for (series, v) in out.iter_mut().zip([dau, month, dau / month]) {
            series.push((wk.format("%Y-%m-%d").to_string(), v));
        }
    }
    out
}

/// The weekly users, adoption and success are those of every user, past
/// the engine's rows (#1184).
#[tokio::test]
async fn weekly_users_are_right_past_the_row_limit() {
    use crate::whole::tests::{engine, event};
    let now = chrono::Utc::now();
    let mut all = Vec::new();
    for u in 0..30_i64 {
        // Each comes back at their own pace, for as long as they stay.
        for ago in (u % 5..100 - u).step_by(1 + u as usize % 9) {
            let mut e = event(&format!("u{u}"), &format!("s{u}-{ago}"), "$pageview");
            e.timestamp = now - chrono::Duration::days(ago);
            // Two in three open the export, one of them finishes it.
            e.feature = (u % 3 > 0).then(|| "export".to_owned());
            if u % 3 == 1 {
                e.event = "exported".into();
            }
            all.push(e);
        }
    }
    let pairs: Vec<(String, NaiveDate)> = all
        .iter()
        .map(|e| (e.distinct_id.clone(), e.timestamp.date_naive()))
        .collect();
    let map = openlens_featuremap::parse(
        "features:\n  - key: export\n    name: Export\n    success: exported\n    entry: { routes: ['/export'] }\n",
    )
    .map
    .unwrap();
    assert!(all.len() > 200, "more rows than the engine returns here");
    let (_dir, q) = engine(&all, 200);
    let w = weekly(&q, "p", Some(&map), &Filters::default())
        .await
        .unwrap();
    let near = |got: &[(String, f64)], want: &[(String, f64)]| {
        assert_eq!(got.len(), want.len(), "{got:?} {want:?}");
        for (g, w) in got.iter().zip(want) {
            assert!(g.0 == w.0 && (g.1 - w.1).abs() < 1e-9, "{g:?} {w:?}");
        }
    };
    let [dau, mau, stickiness] = by_hand(&pairs, now.date_naive());
    near(&w.dau, &dau);
    near(&w.mau, &mau);
    near(&w.stickiness, &stickiness);
    // The users of each week, by hand: all, with the export, done with it.
    let users = |wk: &str, keep: &dyn Fn(i64) -> bool| {
        let wk = NaiveDate::parse_from_str(wk, "%Y-%m-%d").unwrap();
        let of: BTreeSet<&str> = pairs
            .iter()
            .filter(|(_, d)| monday(*d) == wk)
            .filter(|(u, _)| keep(u[1..].parse().unwrap()))
            .map(|(u, _)| u.as_str())
            .collect();
        of.len() as f64
    };
    for (wk, share) in &w.adoption["export"] {
        let want = users(wk, &|u| u % 3 > 0) / users(wk, &|_| true);
        assert!((share - want).abs() < 1e-9, "{wk}: {share} {want}");
    }
    let (first, last) = (&w.success["export"][0], w.success["export"].last());
    assert!(last.is_some_and(|l| l.0 > first.0), "oldest first");
    for (wk, share) in &w.success["export"][1..] {
        let want = users(wk, &|u| u % 3 == 1) / users(wk, &|u| u % 3 > 0);
        assert!((share - want).abs() < 1e-9, "{wk}: {share} {want}");
    }
}

/// The keys of the largest map do not fit in a query: the series are read
/// all the same (#1184), and of the map's features only.
#[tokio::test]
async fn the_largest_map_has_its_weekly_series() {
    use crate::whole::tests::{engine, event};
    let key = |i: usize| format!("feature-with-a-long-name-{i:03}");
    let mut yaml = String::from("features:\n");
    for i in 0..openlens_featuremap::MAX_FEATURES {
        yaml.push_str(&format!(
            "  - key: {}\n    name: F{i}\n    success: done-{i}\n    entry: {{ routes: ['/f{i}'] }}\n",
            key(i)
        ));
    }
    let map = openlens_featuremap::parse(&yaml).map.unwrap();
    let mut other = event("u1", "s1", "opened");
    other.feature = Some("not-of-the-map".into());
    let (_dir, q) = engine(&[event("u1", "s1", "done-7"), other], 100);
    let w = weekly(&q, "p", Some(&map), &Filters::default())
        .await
        .unwrap();
    assert!((w.adoption_now[&key(7)] - 1.0).abs() < 1e-9);
    assert!((w.success[&key(7)][0].1 - 1.0).abs() < 1e-9);
    assert_eq!(w.success.keys().collect::<Vec<_>>(), [&key(7)]);
}

/// A week under way is averaged over its days so far, and the weeks with
/// nobody in their four weeks are left out.
#[test]
fn weekly_users_fold_into_dau_mau_and_stickiness() {
    let day = |d: u32| NaiveDate::from_ymd_opt(2026, 11, d).unwrap_or_default();
    let today = day(25); // a Wednesday
    let of = |daily, users, month| WeekUsers {
        daily,
        users,
        month,
    };
    // a and b on Monday, a on Tuesday; c two weeks before.
    let per_week = BTreeMap::from([
        (day(9), of(1, 1, 1)),
        (day(16), of(0, 0, 1)),
        (day(23), of(3, 2, 3)),
    ]);
    let w = fold_users(&per_week, today);
    let empty = (String::new(), 0.0);
    let last = w.dau.last().unwrap_or(&empty);
    assert_eq!(last.0, "2026-11-23");
    // Mon 2 users, Tue 1, Wed 0 → 1.0 per day over 3 days.
    assert!((last.1 - 1.0).abs() < 1e-9);
    assert_eq!(
        w.mau.last().map(|x| x.1),
        Some(3.0),
        "c was active 2 weeks ago"
    );
    assert!((w.stickiness.last().map_or(0.0, |x| x.1) - 1.0 / 3.0).abs() < 1e-9);
    assert_eq!(
        w.dau.first().map(|x| x.0.as_str()),
        Some("2026-11-09"),
        "empty weeks skipped"
    );
}

#[test]
fn revenue_in_several_currencies_is_refused_unless_the_rates_convert_it() {
    let today = NaiveDate::from_ymd_opt(2026, 11, 25).unwrap_or_default();
    let rows = vec![
        ("2026-11-20".to_owned(), Some("EUR".to_owned()), 100.0),
        ("2026-11-21".to_owned(), Some("USD".to_owned()), 50.0),
    ];
    let mixed = fold_revenue(&rows, None, today);
    assert!(mixed.now.is_none() && mixed.refused.is_some(), "{mixed:?}");
    // A free order in another currency mixes nothing.
    let mut free = rows.clone();
    free[1].2 = 0.0;
    let one = fold_revenue(&free, None, today);
    assert_eq!((one.refused, one.now), (None, Some(100.0)));
    assert_eq!(one.currency.as_deref(), Some("EUR"));
    let rates = RevenueSettings {
        currency: "EUR".into(),
        rates: [("USD".to_owned(), 0.9)].into_iter().collect(),
    };
    let one = fold_revenue(&rows, Some(&rates), today);
    assert!(one.refused.is_none(), "{one:?}");
    let now = one.now.unwrap_or_default();
    assert!(now > 100.0 && now < 150.0, "USD converted, not added as is");
    assert_eq!(one.series.last().map(|x| x.1), one.now);
}

#[test]
fn adoption_is_a_share_of_the_same_weeks_active_users() {
    let today = NaiveDate::from_ymd_opt(2026, 11, 25).unwrap_or_default();
    // Three users this week, one of them there the week before.
    let week = |d: u32, users: i64| {
        let w = WeekUsers {
            users,
            ..WeekUsers::default()
        };
        (NaiveDate::from_ymd_opt(2026, 11, d).unwrap_or_default(), w)
    };
    let active = BTreeMap::from([week(16, 1), week(23, 3)]);
    let weekly = vec![
        ("2026-11-23".to_owned(), "search".to_owned(), 1),
        ("2026-11-16".to_owned(), "search".to_owned(), 1),
    ];
    let last30 = vec![("search".to_owned(), 2)];
    let features = vec!["search".to_owned(), "invite".to_owned()];
    let (series, now) = fold_adoption(&active, 3, &weekly, &last30, &features, today);
    let s = series.get("search").cloned().unwrap_or_default();
    assert!(
        s.last().map_or(0.0, |x| x.1) < s.first().map_or(0.0, |x| x.1),
        "1 of 3 this week, 1 of 1 the week before: {s:?}"
    );
    assert!(now.get("search").copied().unwrap_or_default() > 0.0);
    assert_eq!(
        now.get("invite").copied(),
        Some(0.0),
        "unused: 0, not unknown"
    );
}
