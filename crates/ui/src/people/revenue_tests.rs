//! People › Revenue (#1357).

#![allow(clippy::unwrap_used)]

use super::*;
use openlens_engine::recurring::{
    AccountRevenue, Behaviour, FeatureUse, InCurrency, Kind, Month, Moved, Recurring, SmallMoved,
};

fn page(v: &RevenueView<'_>) -> String {
    let p = ProjectInfo {
        id: "d",
        name: "D",
        key: "k",
    };
    let f = Filters {
        environment: "production".into(),
        ..Filters::default()
    };
    revenue(&p, &Board::default(), &f, v).into_string()
}

fn subscribed(r: &Recurring) -> String {
    page(&RevenueView {
        recurring: Some(r),
        ..RevenueView::default()
    })
}

/// The card whose heading has this id.
fn card<'a>(html: &'a str, id: &str) -> &'a str {
    let at = html.find(&format!("aria-labelledby=\"{id}\"")).unwrap();
    &html[at..at + html[at..].find("</section>").unwrap()]
}

/// An account that pays `now` and paid `before`, on 9 December.
fn moved(account: &str, kind: Kind, now: f64, before: f64) -> Moved {
    Moved {
        account: account.into(),
        kind,
        at: "2026-12-09T10:00:00Z".into(),
        now,
        before,
        plan: Some("Team".into()),
        plan_before: Some("Team".into()),
        seats: None,
        seats_before: None,
        users: 8,
        active: Some(6),
    }
}

/// From 8420 to 8890 in December, which is not over.
fn euros() -> InCurrency {
    let month = |month: &str, start, end| Month {
        month: month.into(),
        start,
        end,
        accounts: 41,
        ..Month::default()
    };
    InCurrency {
        currency: "EUR".into(),
        now: 8890.0,
        accounts: 41,
        months: vec![
            month("2026-11", 8000.0, 8420.0),
            Month {
                partial: true,
                new: 640.0,
                resurrected: 100.0,
                expansion: 400.0,
                contraction: 270.0,
                churned: 400.0,
                quick_ratio: Some(1.7),
                ..month("2026-12", 8420.0, 8890.0)
            },
        ],
        by_account: vec![AccountRevenue {
            account: "umbrella".into(),
            users: 8,
            plan: Some("Team".into()),
            now: 320.0,
            before: 0.0,
            trend: vec![0.0, 320.0],
        }],
        ..InCurrency::default()
    }
}

fn report(currencies: Vec<InCurrency>) -> Recurring {
    Recurring {
        environment: "production".into(),
        currencies,
        ..Recurring::default()
    }
}

#[test]
fn the_month_in_progress_says_so_and_the_scale_says_where_it_starts() {
    let html = subscribed(&report(vec![euros()]));
    assert!(
        html.contains("<strong>8890 EUR</strong> a month, from 41 accounts"),
        "{html}"
    );
    let months = card(&html, "rec-eur");
    assert!(
        months.contains("<strong>+470 EUR</strong> in December so far."),
        "{months}"
    );
    assert!(months.contains("Dec, so far"), "{months}");
    let steps = card(&html, "moved-eur");
    for said in [
        "What moved it in December so far",
        "1140 EUR came in, 670 EUR went out.",
        "The scale starts near 8420 EUR, not at zero",
        "Start 8420, New +640, Back +100, More +400, Less −270, Left −400, Now 8890",
    ] {
        assert!(steps.contains(said), "{said}: {steps}");
    }
    // A sign says which way, not a colour.
    for tone in ["tone-better", "tone-lost", "tone-worse"] {
        assert!(!steps.contains(tone), "{tone}: {steps}");
    }
    for old in ["Expansion", "Contraction", "Churned revenue", "Resurrected"] {
        assert!(!html.contains(old), "{old}: {html}");
    }
}

#[test]
fn an_account_that_moved_says_when_with_what_and_opens_its_line() {
    let mut c = euros();
    let mut seats = moved("globex", Kind::More, 540.0, 360.0);
    (seats.seats, seats.seats_before) = (Some(15), Some(9));
    let mut plan = moved("initech", Kind::Less, 100.0, 200.0);
    plan.plan_before = Some("Pro".into());
    plan.active = None;
    let mut left = moved("hooli", Kind::Left, 0.0, 280.0);
    left.active = Some(0);
    c.moved = vec![moved("umbrella", Kind::New, 320.0, 0.0), left, seats, plan];
    c.moved_small = SmallMoved {
        accounts: 2,
        now: 20.0,
        before: 50.0,
    };
    let html = subscribed(&report(vec![c]));
    let list = card(&html, "who-eur");
    for said in [
        "New on 9 Dec 2026, plan Team",
        "Left on 9 Dec 2026",
        "More: 6 more seats, on 9 Dec 2026",
        "Less: plan Team, was Pro, on 9 Dec 2026",
        "+320 EUR",
        "−280 EUR",
        "6 of 8 active",
        "Nobody active",
        "8 known users",
        "2 accounts with fewer than 3 known users moved too",
        "href=\"/p/d/accounts?account=globex&amp;all=1&amp;env=production#acc-open\"",
    ] {
        assert!(list.contains(said), "{said}: {list}");
    }
}

#[test]
fn two_currencies_have_their_own_cards_and_no_total() {
    let dollars = InCurrency {
        currency: "USD".into(),
        now: 110.0,
        accounts: 1,
        ..euros()
    };
    let html = subscribed(&report(vec![euros(), dollars]));
    for id in ["rec-eur", "rec-usd", "moved-usd", "who-usd"] {
        assert_eq!(html.matches(&format!("id=\"{id}\"")).count(), 1, "{id}");
    }
    assert!(html.contains("from 1 account"), "{html}");
    assert!(!html.contains("9000"), "{html}");
    assert!(html.contains("Currencies are not added up"), "{html}");
    assert!(!html.contains(" style="), "{html}");
}

#[test]
fn what_they_use_is_in_counts() {
    let r = Recurring {
        behaviour: Some(Behaviour {
            days: 90,
            accounts_more: 6,
            accounts_less: 4,
            features: vec![FeatureUse {
                feature: "export".into(),
                more: 5,
                less: 1,
            }],
        }),
        ..report(vec![euros()])
    };
    let html = subscribed(&r);
    let card = card(&html, "rec-use-h");
    assert!(
        card.contains("<strong>5</strong> of 6") && card.contains("<strong>1</strong> of 4"),
        "{card}"
    );
}

/// Subscriptions that cannot be read are not an app without a payment.
#[test]
fn subscriptions_that_cannot_be_read_are_said() {
    let html = page(&RevenueView {
        recurring_unread: true,
        ..RevenueView::default()
    });
    assert!(html.contains("The subscriptions could not be read now"));
    assert!(!html.contains("No payment"), "{html}");
    let none = page(&RevenueView::default());
    assert!(none.contains("No payment recorded yet") && !none.contains("could not be read"));
}
