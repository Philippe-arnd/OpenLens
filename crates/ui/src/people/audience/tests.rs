//! The Audience page's tests (#1349).

use super::*;
use openlens_engine::people_list::Totals;
use openlens_engine::use_shape::Group;

fn week(from: &str, to: &str, left: i64) -> Growth {
    Growth {
        from: from.into(),
        to: to.into(),
        active: 229,
        before: 260,
        new: 14,
        back: 7,
        stayed: 208,
        left,
        change: -31,
        quick_ratio: Some(0.4),
    }
}

fn shape(growth: Vec<Growth>) -> Shape {
    Shape {
        environment: "production".into(),
        feature: None,
        account: None,
        period_days: 7,
        period_from: "asked",
        people: 229,
        active_days: vec![100, 60, 30, 20, 10, 5, 4],
        growth,
        accounts: None,
        roles: vec![Group {
            key: "member".into(),
            people: 40,
            active_days: vec![10, 10, 10, 5, 5, 0, 0],
        }],
        features: Vec::new(),
        sentences: vec!["More people left than came.".into(), "Of 229 people".into()],
        unavailable_days: Vec::new(),
        uncounted_days: Vec::new(),
        notes: Vec::new(),
    }
}

fn weeks() -> Shape {
    shape(vec![
        week("2026-12-15", "2026-12-21", 21),
        week("2026-12-22", "2026-12-28", 52),
    ])
}

fn person(id: &str, state: State, days: &[&str], account: Option<&str>) -> Listed {
    Listed {
        id: id.into(),
        role: Some("member".into()),
        account: account.map(str::to_owned),
        small_account: account.is_none(),
        days: days.iter().map(|d| (*d).to_owned()).collect(),
        last_day: "2026-11-27".into(),
        state,
    }
}

fn list(days: i64, from: &str) -> PeopleList {
    PeopleList {
        environment: "production".into(),
        period_days: days,
        from: from.into(),
        to: "2026-12-28".into(),
        state: Keep::All,
        totals: Totals {
            all: 312,
            new: 33,
            back: 8,
            left: 16,
        },
        page: 1,
        people: vec![
            person(
                "ann",
                State::New,
                &["2026-12-01", "2026-12-02"],
                Some("Acme"),
            ),
            person("bob", State::Stayed, &["2026-12-28"], None),
        ],
        more: true,
        search_cut: false,
        uncounted_days: Vec::new(),
    }
}

fn ask() -> AudienceAsk {
    AudienceAsk {
        period: "month".into(),
        page: 1,
        ..AudienceAsk::default()
    }
}

fn page(v: &AudienceView<'_>) -> String {
    let p = ProjectInfo {
        id: "p1",
        name: "P",
        key: "k",
    };
    let f = Filters {
        role: Some("member".into()),
        ..Filters::default()
    };
    audience(&p, &Board::default(), &f, v).into_string()
}

/// No person has a name.
static NO_NAMES: std::sync::LazyLock<crate::PeopleNames> =
    std::sync::LazyLock::new(crate::PeopleNames::new);

fn view<'a>(ask: &'a AudienceAsk, s: &'a Shape, l: &'a PeopleList) -> AudienceView<'a> {
    AudienceView {
        ask,
        counted: Counted::People,
        weeks: Some(s),
        shape: Some(s),
        list: Some(l),
        people: &NO_NAMES,
        refused: None,
        accounts: Some(false),
        home: &FromHome::BeingCounted,
    }
}

/// The sentence gives two numbers and claims nothing else.
#[test]
fn the_sentence_says_who_left_in_two_weeks_and_nothing_else() {
    let html = left_line(&weeks().growth).into_string();
    assert_eq!(
        html,
        "<p><strong>52 left</strong> in the last week, 21 the week before.</p>"
    );
    assert!(left_line(&[]).into_string().is_empty());
    let (ask, s, l) = (ask(), weeks(), list(28, "2026-12-01"));
    let html = page(&view(&ask, &s, &l));
    assert!(
        html.contains(&html_of(&s)) && !html.contains("More people left"),
        "{html}"
    );
    assert!(html.contains("Whole days in UTC, up to yesterday"));
    assert!(
        html.contains("<strong>229</strong> active people, 260 before"),
        "{html}"
    );
}

fn html_of(s: &Shape) -> String {
    left_line(&s.growth).into_string()
}

/// The pills, the pages and the search keep the filters and the period.
#[test]
fn a_state_a_page_and_a_search_keep_the_filters_and_the_period() {
    let mut ask = ask();
    ask.period = "week".into();
    ask.state = Keep::Left;
    let (s, l) = (weeks(), list(7, "2026-12-22"));
    let html = page(&view(&ask, &s, &l)).replace("&amp;", "&");
    assert!(html.contains("audience?period=week&state=new&"), "{html}");
    assert!(
        html.contains("audience?period=week&state=left&page=2&"),
        "{html}"
    );
    assert!(
        html.contains(r#"name="state" value="left""#)
            && html.contains(r#"name="period" value="week""#)
    );
    assert!(html.matches("role=member").count() >= 6, "{html}");
    assert!(
        html.contains("Active in the 7 days before this period"),
        "{html}"
    );
    assert!(
        html.contains("Left <span class=\"num\">16</span>"),
        "{html}"
    );
}

/// A square is a day, or a week in a long period, and its text says so.
#[test]
fn a_long_period_has_one_square_a_week() {
    let l = list(28, "2026-12-01");
    let html = squares(&l, &l.people[0]).into_string();
    assert!(html.contains("2 active days of 28"), "{html}");
    assert_eq!(html.matches("<rect").count(), 28);
    let l = list(84, "2026-10-06");
    let html = squares(&l, &l.people[0]).into_string();
    assert!(html.contains("1 active week of 12"), "{html}");
    assert_eq!(html.matches("<rect").count(), 12);
}

#[test]
fn the_page_says_whom_it_counts() {
    let (ask, s, l) = (ask(), weeks(), list(28, "2026-12-01"));
    let of = |counted| {
        page(&AudienceView {
            counted,
            ..view(&ask, &s, &l)
        })
    };
    let html = of(Counted::InDetail);
    assert!(
        html.contains("active people measured in detail, 260 before"),
        "{html}"
    );
    assert!(html.contains("People measured in detail</h2>"), "{html}");
    let html = of(Counted::Visitors);
    assert!(html.contains("active visitors, 260 before"), "{html}");
    let html = of(Counted::People);
    assert!(
        !html.contains("in detail") && html.contains("People</h2>"),
        "{html}"
    );
}

/// A small account is never named, and a line opens the person.
#[test]
fn a_line_opens_the_person_and_names_no_small_account() {
    let (ask, s, l) = (ask(), weeks(), list(28, "2026-12-01"));
    let html = page(&view(&ask, &s, &l));
    assert!(
        html.contains("/p/p1/people/ann") && html.contains("Acme"),
        "{html}"
    );
    assert!(html.contains("Small account"), "{html}");
}

#[test]
fn each_part_fails_alone() {
    let (ask, s, l) = (ask(), weeks(), list(28, "2026-12-01"));
    let whole = view(&ask, &s, &l);
    let said = "Could not be read now";
    assert!(!page(&whole).contains(said));
    let no_list = page(&AudienceView {
        list: None,
        ..whole
    });
    assert_eq!(no_list.matches(said).count(), 1, "{no_list}");
    assert!(no_list.contains("52 left") && !no_list.contains("people/ann"));
    let no_charts = page(&AudienceView {
        weeks: None,
        shape: None,
        ..whole
    });
    assert_eq!(no_charts.matches(said).count(), 2, "{no_charts}");
    assert!(no_charts.contains("people/ann"));
    let refused = page(&AudienceView {
        list: None,
        refused: Some("search is longer than 200 bytes"),
        ..whole
    });
    assert!(refused.contains("longer than 200") && refused.contains("Show everyone"));
}

/// An app whose accounts cannot be read may send some.
#[test]
fn accounts_that_cannot_be_read_are_not_no_account() {
    let (ask, s, l) = (ask(), weeks(), list(28, "2026-12-01"));
    let of = |accounts| {
        page(&AudienceView {
            accounts,
            ..view(&ask, &s, &l)
        })
    };
    let said = "whether your app sends them could not be read now";
    let html = of(None);
    assert!(html.contains(said) && html.contains("href=\"/p/p1/accounts"));
    let html = of(Some(true));
    assert!(!html.contains(said) && html.contains("companies or teams"));
    let html = of(Some(false));
    assert!(!html.contains(said) && !html.contains("companies or teams"));
}

#[test]
fn a_share_link_has_no_list() {
    let (ask, s, l) = (ask(), weeks(), list(28, "2026-12-01"));
    let html = crate::render_shared(|| maud::PreEscaped(page(&view(&ask, &s, &l)))).into_string();
    assert!(
        html.contains("52 left") && !html.contains("people/ann"),
        "{html}"
    );
}
