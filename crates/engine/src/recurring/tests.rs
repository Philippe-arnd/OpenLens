//! Recurring revenue on planted subscriptions (#1102).

use super::*;
use chrono::TimeZone;

fn day(y: i32, m: u32, d: u32) -> DateTime<Utc> {
    Utc.with_ymd_and_hms(y, m, d, 12, 0, 0).unwrap()
}

/// `account` pays `amount` a month from `at` (0: it canceled).
fn sub(account: &str, at: DateTime<Utc>, amount: f64) -> SubscriptionChange {
    let status = if amount > 0.0 { "active" } else { "canceled" };
    SubscriptionChange {
        subscription: account.to_owned(),
        at: at.timestamp_millis(),
        account: account.to_owned(),
        plan: Some("pro".to_owned()),
        amount,
        currency: "EUR".to_owned(),
        months: 1,
        status: status.to_owned(),
        seats: None,
    }
}

fn sorted(mut v: Vec<SubscriptionChange>) -> Vec<SubscriptionChange> {
    v.sort_by(|a, b| (&a.subscription, a.at).cmp(&(&b.subscription, b.at)));
    v
}

fn planted() -> Vec<SubscriptionChange> {
    sorted(vec![
        // Up in April.
        sub("grows", day(2026, 1, 10), 100.0),
        sub("grows", day(2026, 4, 5), 150.0),
        // Down in April.
        sub("shrinks", day(2026, 1, 20), 80.0),
        sub("shrinks", day(2026, 4, 9), 30.0),
        // Gone in March, back in May.
        sub("returns", day(2026, 2, 1), 50.0),
        sub("returns", day(2026, 3, 3), 0.0),
        sub("returns", day(2026, 5, 2), 60.0),
        // Gone in April.
        sub("leaves", day(2026, 2, 7), 40.0),
        sub("leaves", day(2026, 4, 30), 0.0),
        // A year paid at once: 10 a month, from April.
        SubscriptionChange {
            months: 12,
            ..sub("yearly", day(2026, 4, 2), 120.0)
        },
        // A trial brings nothing.
        SubscriptionChange {
            status: "trialing".to_owned(),
            ..sub("tries", day(2026, 4, 2), 500.0)
        },
    ])
}

/// The acceptance criterion: whatever moved, the movements add up to the
/// change, month after month.
#[test]
fn movements_add_up_to_the_change_in_recurring_revenue() {
    let users = HashMap::from([("grows".to_owned(), 5), ("leaves".to_owned(), 3)]);
    let out = compute(&planted(), None, &users, day(2026, 5, 20), 50);
    assert_eq!(out.len(), 1);
    let eur = &out[0];
    let months: Vec<&str> = eur.months.iter().map(|m| m.month.as_str()).collect();
    assert_eq!(
        months,
        ["2026-01", "2026-02", "2026-03", "2026-04", "2026-05"]
    );
    let mut last = 0.0;
    for m in &eur.months {
        assert!((m.start - last).abs() < 1e-9, "{m:?}");
        let sum = m.start + m.new + m.resurrected + m.expansion - m.contraction - m.churned;
        assert!((sum - m.end).abs() < 1e-9, "{m:?}");
        last = m.end;
    }
    let april = &eur.months[3];
    assert_eq!(
        (
            april.start,
            april.new,
            april.expansion,
            april.contraction,
            april.churned
        ),
        (220.0, 10.0, 50.0, 50.0, 40.0)
    );
    assert_eq!(april.quick_ratio, Some(60.0 / 90.0));
    assert_eq!(april.net_retention, Some(180.0 / 220.0));
    assert_eq!(april.gross_retention, Some(130.0 / 220.0));
    let may = &eur.months[4];
    assert_eq!((may.resurrected, may.new, may.partial), (60.0, 0.0, true));
    // Nothing lost: no ratio, rather than an infinite one.
    assert_eq!(may.quick_ratio, None);
    assert_eq!((eur.now, eur.accounts), (250.0, 4));
    // January started from nothing: no retention.
    assert_eq!(eur.months[0].net_retention, None);
}

#[test]
fn an_account_under_three_users_is_counted_and_never_named() {
    let users = HashMap::from([("grows".to_owned(), 5), ("shrinks".to_owned(), 2)]);
    let out = compute(&planted(), None, &users, day(2026, 5, 20), 50);
    let eur = &out[0];
    assert_eq!(eur.by_account.len(), 1);
    let a = &eur.by_account[0];
    assert_eq!(
        (a.account.as_str(), a.now, a.before),
        ("grows", 150.0, 150.0)
    );
    assert_eq!(a.trend, [100.0, 100.0, 100.0, 150.0, 150.0]);
    // shrinks 30, returns 60, yearly 10.
    assert_eq!((eur.small.accounts, eur.small.now), (3, 100.0));
    let json = serde_json::to_string(&out).unwrap();
    for hidden in ["shrinks", "returns", "leaves", "yearly", "tries"] {
        assert!(!json.contains(hidden), "{json}");
    }
}

#[test]
fn currencies_convert_with_the_maps_rates_or_stay_apart() {
    let rows = sorted(vec![
        sub("a", day(2026, 4, 2), 100.0),
        SubscriptionChange {
            currency: "USD".to_owned(),
            ..sub("b", day(2026, 4, 2), 100.0)
        },
    ]);
    let now = day(2026, 5, 20);
    assert_eq!(compute(&rows, None, &HashMap::new(), now, 50).len(), 2);
    assert!(weeks(&rows, None, now).refused.is_some());
    let rates = RevenueSettings {
        currency: "EUR".to_owned(),
        rates: BTreeMap::from([("USD".to_owned(), 0.9)]),
    };
    let out = compute(&rows, Some(&rates), &HashMap::new(), now, 50);
    assert_eq!(out.len(), 1);
    assert!((out[0].now - 190.0).abs() < 1e-9);
    let w = weeks(&rows, Some(&rates), now);
    assert_eq!(w.currency.as_deref(), Some("EUR"));
    assert!((w.now.unwrap() - 190.0).abs() < 1e-9);
}

#[test]
fn a_currency_that_brought_nothing_does_not_refuse_the_goal() {
    let now = day(2026, 5, 20);
    let usd = |c: SubscriptionChange| SubscriptionChange {
        currency: "USD".to_owned(),
        ..c
    };
    let mut rows = vec![
        sub("pays", day(2026, 4, 2), 100.0),
        // Gone a year ago, and a trial.
        usd(sub("left", day(2025, 5, 1), 80.0)),
        usd(sub("left", day(2025, 6, 1), 0.0)),
        usd(SubscriptionChange {
            status: "trialing".to_owned(),
            ..sub("tries", day(2026, 5, 2), 500.0)
        }),
    ];
    let w = weeks(&sorted(rows.clone()), None, now);
    assert_eq!(w.refused, None);
    assert_eq!((w.currency.as_deref(), w.now), (Some("EUR"), Some(100.0)));
    // One that paid during these weeks is in the series: still refused.
    rows.push(usd(sub("stopped", day(2026, 4, 20), 80.0)));
    rows.push(usd(sub("stopped", day(2026, 5, 10), 0.0)));
    let w = weeks(&sorted(rows), None, now);
    assert!(w.refused.is_some() && w.now.is_none(), "{w:?}");
}

#[test]
fn weeks_start_with_the_first_subscription_and_none_gives_no_value() {
    assert_eq!(weeks(&[], None, day(2026, 5, 20)).now, None);
    let rows = [sub("a", day(2026, 5, 6), 10.0)];
    let w = weeks(&rows, None, day(2026, 5, 20));
    assert_eq!(
        w.series,
        [
            ("2026-05-04".to_owned(), 10.0),
            ("2026-05-11".to_owned(), 10.0),
            ("2026-05-18".to_owned(), 10.0)
        ]
    );
    // Everything canceled is a value: nothing comes in.
    let gone = [rows[0].clone(), sub("a", day(2026, 5, 19), 0.0)];
    assert_eq!(weeks(&gone, None, day(2026, 5, 20)).now, Some(0.0));
}

#[test]
fn accounts_that_pay_more_and_less_are_told_apart() {
    // Against 90 days before, when `yearly` did not pay yet.
    let (more, less) = sides(&planted(), None, day(2026, 5, 20));
    assert_eq!(more, ["grows", "returns"]);
    assert_eq!(less, ["shrinks", "leaves"]);
    // The same price in another currency is neither more nor less.
    let moved = [
        SubscriptionChange {
            currency: "USD".into(),
            ..sub("a", day(2026, 1, 5), 100.0)
        },
        sub("a", day(2026, 4, 5), 100.0),
    ];
    let (more, less) = sides(&moved, None, day(2026, 5, 20));
    assert!(more.is_empty() && less.is_empty(), "{more:?} {less:?}");
    // The seats held now: a canceled subscription holds none.
    let rows = [
        SubscriptionChange {
            seats: Some(4),
            ..sub("a", day(2026, 5, 1), 10.0)
        },
        SubscriptionChange {
            seats: Some(9),
            ..sub("b", day(2026, 5, 1), 0.0)
        },
    ];
    let held = seats(&rows, day(2026, 5, 20));
    assert_eq!(held, BTreeMap::from([("a".to_owned(), 4)]));
}

fn known(names: &[&str], n: i64) -> HashMap<String, i64> {
    names.iter().map(|a| ((*a).to_owned(), n)).collect()
}

/// `account` on `plan` with `seats`, `amount` a month from `at`.
fn seated(
    account: &str,
    at: DateTime<Utc>,
    amount: f64,
    plan: &str,
    seats: i64,
) -> SubscriptionChange {
    SubscriptionChange {
        plan: Some(plan.to_owned()),
        seats: Some(seats),
        ..sub(account, at, amount)
    }
}

/// One account per kind (#1356), and their changes are the whole change of
/// the accounts named.
#[test]
fn each_kind_of_move_is_told_and_they_add_up() {
    let rows = sorted(vec![
        sub("new", day(2026, 5, 10), 25.0),
        sub("back", day(2026, 1, 1), 40.0),
        sub("back", day(2026, 2, 1), 0.0),
        sub("back", day(2026, 5, 11), 45.0),
        sub("more", day(2026, 1, 1), 100.0),
        sub("more", day(2026, 5, 1), 160.0),
        sub("less", day(2026, 1, 1), 80.0),
        sub("less", day(2026, 5, 2), 70.0),
        sub("left", day(2026, 1, 1), 50.0),
        sub("left", day(2026, 5, 3), 0.0),
        // Not in the list: the same as 30 days ago.
        sub("still", day(2026, 1, 1), 500.0),
        // Nor one that moved and came back to the same amount.
        sub("swings", day(2026, 1, 1), 10.0),
        sub("swings", day(2026, 5, 4), 30.0),
        sub("swings", day(2026, 5, 5), 10.0),
    ]);
    let names = ["new", "back", "more", "less", "left", "still", "swings"];
    let out = compute(&rows, None, &known(&names, 3), day(2026, 5, 20), 50);
    let eur = &out[0];
    let got: Vec<_> = (eur.moved.iter())
        .map(|m| (m.account.as_str(), m.kind, m.now - m.before))
        .collect();
    let want = [
        ("more", Kind::More, 60.0),
        ("left", Kind::Left, -50.0),
        ("back", Kind::Back, 45.0),
        ("new", Kind::New, 25.0),
        ("less", Kind::Less, -10.0),
    ];
    assert_eq!(got, want);
    let moved: f64 = eur.moved.iter().map(|m| m.now - m.before).sum();
    let all: f64 = eur.by_account.iter().map(|a| a.now - a.before).sum();
    assert!((moved - all).abs() < 1e-9, "{eur:?}");
    assert_eq!(eur.moved[1].at, "2026-05-03T12:00:00.000Z");
    // Nobody read the events yet.
    assert!(eur.moved.iter().all(|m| m.active.is_none()));
}

/// A change of seats and of plan on the same day: both are given, and
/// neither is called the cause.
#[test]
fn a_change_of_seats_and_plan_gives_both() {
    let rows = sorted(vec![
        seated("acme", day(2026, 1, 1), 100.0, "team", 10),
        seated("acme", day(2026, 5, 1), 300.0, "business", 15),
        seated("gone", day(2026, 1, 1), 20.0, "team", 2),
        SubscriptionChange {
            status: "canceled".to_owned(),
            ..seated("gone", day(2026, 5, 1), 20.0, "team", 2)
        },
    ]);
    let users = known(&["acme", "gone"], 4);
    let out = compute(&rows, None, &users, day(2026, 5, 20), 50);
    let [acme, gone] = out[0].moved.as_slice() else {
        panic!("{out:?}");
    };
    assert_eq!(acme.plan_before.as_deref(), Some("team"));
    assert_eq!(acme.plan.as_deref(), Some("business"));
    assert_eq!((acme.seats_before, acme.seats), (Some(10), Some(15)));
    // Its last plan, and no seat that it still pays.
    assert_eq!(
        (gone.kind, gone.plan.as_deref()),
        (Kind::Left, Some("team"))
    );
    assert_eq!((gone.seats_before, gone.seats), (Some(2), None));
}

/// Fewer than 3 known users: one total, also for an account that left.
#[test]
fn a_small_account_that_moved_is_never_named() {
    let rows = sorted(vec![
        sub("duo", day(2026, 1, 1), 50.0),
        sub("duo", day(2026, 5, 1), 0.0),
        sub("solo", day(2026, 5, 1), 30.0),
        sub("trio", day(2026, 1, 1), 60.0),
        sub("trio", day(2026, 5, 1), 0.0),
    ]);
    let mut users = known(&["duo"], 2);
    users.insert("trio".to_owned(), 3);
    let out = compute(&rows, None, &users, day(2026, 5, 20), 50);
    let names: Vec<&str> = out[0].moved.iter().map(|m| m.account.as_str()).collect();
    assert_eq!(names, ["trio"]);
    let small = &out[0].moved_small;
    assert_eq!((small.accounts, small.now, small.before), (2, 30.0, 50.0));
    let told = serde_json::to_string(&out).unwrap();
    assert!(!told.contains("duo") && !told.contains("solo"), "{told}");
}

/// The limit keeps the largest changes, not the largest payers.
#[test]
fn the_limit_keeps_the_largest_change() {
    let rows = sorted(vec![
        sub("big", day(2026, 1, 1), 900.0),
        sub("big", day(2026, 5, 1), 901.0),
        sub("small", day(2026, 1, 1), 60.0),
        sub("small", day(2026, 5, 1), 10.0),
    ]);
    let users = known(&["big", "small"], 5);
    let out = compute(&rows, None, &users, day(2026, 5, 20), 1);
    assert_eq!(out[0].by_account[0].account, "big");
    assert_eq!(out[0].moved[0].account, "small");
    assert_eq!((out[0].moved.len(), out[0].moved_more), (1, 1));
}

/// A subscription that changes currency leaves one and is new in the other.
#[test]
fn a_change_of_currency_is_dated_on_both_sides() {
    let rows = vec![
        sub("acme", day(2026, 1, 1), 100.0),
        SubscriptionChange {
            currency: "USD".to_owned(),
            ..sub("acme", day(2026, 5, 1), 110.0)
        },
    ];
    let out = compute(&rows, None, &known(&["acme"], 3), day(2026, 5, 20), 50);
    let got: Vec<_> = (out.iter())
        .flat_map(|c| &c.moved)
        .map(|m| (m.kind, m.at.as_str()))
        .collect();
    let at = "2026-05-01T12:00:00.000Z";
    assert_eq!(got, [(Kind::Left, at), (Kind::New, at)]);
}
