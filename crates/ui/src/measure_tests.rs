//! The tests of the measure tile, its small curve and its big chart.

use super::*;

const ALL: [Standing; 4] = [
    Standing::None,
    Standing::Better,
    Standing::Close,
    Standing::Worse,
];

fn demo(standing: Standing, act: TileAct<'static>) -> String {
    tile(&Tile {
        icon: "user-minus",
        name: "Churn",
        figure: Figure::Value {
            now: "6.4%",
            before: Some("7.1%"),
        },
        standing,
        days: &[Some(1.0), None, Some(2.0)],
        act,
    })
    .into_string()
}

/// Four standings: four colours, and an icon with its words for all but
/// "no goal".
#[test]
fn each_standing_has_its_colour_and_its_icon() {
    let pages = ALL.map(|s| demo(s, TileAct::Still));
    for (i, a) in pages.iter().enumerate() {
        assert!(pages[i + 1..].iter().all(|b| a != b));
        assert_eq!(a.contains("mt-state"), ALL[i] != Standing::None, "{a}");
        assert!(a.contains(ALL[i].label()));
    }
    let classes = ALL.map(|s| Tone::from(s).class());
    assert!((0..4).all(|i| !classes[i + 1..].contains(&classes[i])));
}

/// A tile that picks its chart is a radio button inside its label: no
/// script, and the arrow keys work.
#[test]
fn a_tile_picks_its_chart_without_a_script() {
    let html = demo(
        Standing::Close,
        TileAct::Pick {
            id: "m-churn",
            group: "m",
            value: "churn",
            checked: true,
        },
    );
    assert!(html.starts_with("<label") && html.contains(r#"for="m-churn""#));
    assert!(html.contains(r#"type="radio" id="m-churn" name="m" value="churn" checked"#));
    assert!(demo(Standing::None, TileAct::Link("/p/p1/churn")).starts_with("<a "));
}

fn whole(v: f64) -> String {
    format!("{v:.0}")
}

fn days(values: &[Option<f64>]) -> Vec<Day<'static>> {
    const NAMES: [&str; 6] = [
        "2026-12-01",
        "2026-12-02",
        "2026-12-03",
        "2026-12-04",
        "2026-12-05",
        "2026-12-06",
    ];
    NAMES
        .iter()
        .zip(values)
        .map(|(day, v)| Day {
            day,
            value: *v,
            before: None,
        })
        .collect()
}

fn chart<'a>(days: &'a [Day<'a>], goal: Option<GoalLine<'a>>) -> Chart<'a> {
    Chart {
        name: "Active people",
        days,
        before: "6 days before",
        show: &whole,
        whole: true,
        goal,
        standing: Standing::None,
        releases: &[],
    }
}

#[test]
fn any_series_is_a_valid_drawing() {
    for values in [
        vec![],
        vec![Some(3.0)],
        vec![None, None],
        vec![Some(0.0); 4],
        vec![Some(7.0); 3],
        vec![Some(1.0), None, Some(4.0), Some(2.0)],
        vec![Some(-2.0), Some(f64::NAN), Some(f64::INFINITY), Some(1e300)],
    ] {
        let html = big_chart(&chart(&days(&values), None)).into_string()
            + &small_curve(&values).into_string();
        for bad in ["NaN", "inf"] {
            assert!(!html.contains(bad), "{values:?}: {html}");
        }
    }
}

/// A day without a value breaks the line, and is not a zero.
#[test]
fn a_gap_is_a_gap() {
    let lines = |values: &[Option<f64>]| {
        small_curve(values)
            .into_string()
            .matches("<polyline")
            .count()
    };
    assert_eq!(lines(&[Some(1.0), Some(2.0), Some(3.0)]), 1);
    assert_eq!(lines(&[Some(1.0), None, Some(3.0)]), 2);
    let days = days(&[Some(5.0), None, Some(6.0)]);
    let html = big_chart(&chart(&days, None)).into_string();
    assert!(html.contains("Not measured") && html.contains("<td class=\"num\">—</td>"));
}

/// A period before that is not known has no line, no name and no column.
#[test]
fn a_young_app_has_no_period_before() {
    let mut days = days(&[Some(5.0), Some(6.0)]);
    let html = big_chart(&chart(&days, None)).into_string();
    assert!(!html.contains("before"), "{html}");
    days[0].before = Some(4.0);
    let html = big_chart(&chart(&days, None)).into_string();
    assert_eq!(html.matches("6 days before").count(), 2, "{html}");
}

/// The goal is drawn between the top and the foot, however far it is.
#[test]
fn a_far_goal_is_inside_the_drawing() {
    let days = days(&[Some(5.0), Some(6.0)]);
    for target in [0.0, 5.5, 4000.0] {
        let goal = Some(GoalLine {
            target,
            words: "4,000 or more",
        });
        let html = big_chart(&chart(&days, goal)).into_string();
        let line = html.split(r#"<line class="goal""#).nth(1).unwrap();
        let y = line.split("y1=\"").nth(1).unwrap();
        let y: f64 = y.split('"').next().unwrap().parse().unwrap();
        assert!((TOP..=FLOOR).contains(&y), "{target}: {y}");
        assert!(html.contains("Goal: 4,000 or more"));
    }
}

/// Releases on near days share one label; the table names them all.
#[test]
fn near_releases_share_one_label() {
    let days = days(&[Some(1.0); 6]);
    let labels = |releases: &[Release<'_>]| {
        let mut c = chart(&days, None);
        c.releases = releases;
        let html = big_chart(&c).into_string();
        for r in releases {
            assert!(html.contains(r.name), "{html}");
        }
        (html.matches("<g class=\"rel\">").count(), html)
    };
    let of = |day, name| Release { day, name };
    let near = [of("2026-12-02", "v2.3"), of("2026-12-03", "v2.4")];
    let (count, html) = labels(&near);
    assert!(count == 1 && html.contains(">2 releases<"));
    let far = [of("2026-12-02", "v2.3"), of("2026-12-05", "v2.4")];
    assert_eq!(labels(&far).0, 2);
}

/// The name of a chart: the measure, the first and the last value, the
/// goal, and the standing.
#[test]
fn a_chart_is_a_sentence_for_a_screen_reader() {
    let days = days(&[None, Some(98.0), Some(120.0), Some(123.0), None]);
    let mut c = chart(
        &days,
        Some(GoalLine {
            target: 100.0,
            words: "100 or more",
        }),
    );
    c.standing = Standing::Better;
    assert_eq!(
        sentence(&c, "Goal"),
        "Active people: from 98 on 2 December to 123 on 4 December. Goal: 100 or more. The period is better than the goal."
    );
}
