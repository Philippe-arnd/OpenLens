//! The Focus board's daily curves (#1059): the Trends card's chart, its
//! metrics and its table, split from `tests.rs` to keep each file under
//! 1000 lines (#307).

use super::tests::{between, curves, full, page};
use super::*;

#[test]
fn a_bigger_day_is_drawn_higher_and_a_day_without_a_value_breaks_the_line() {
    let mut b = full();
    let mut c = curves(5);
    for (d, n) in c.series.iter_mut().zip([0, 0, 0, 0, 0, 8, 80, 40, 0, 79]) {
        d.users = n;
        d.lcp_p75 = (n > 0).then_some(n as f64 * 30.0);
    }
    b.curves = Some(c);
    let card = charts::trends("p1", &b, &[]).into_string();
    // The first chart is active users: one point per day of the window.
    let chart = between(&card, r#"<svg class="tchart""#, "</svg>");
    let from = r#"<polyline class="cur" points=""#;
    let at = chart.find(from).unwrap() + from.len();
    let line = &chart[at..at + chart[at..].find('"').unwrap()];
    let ys: Vec<f64> = line
        .split(' ')
        .map(|p| p.split(',').nth(1).unwrap().parse().unwrap())
        .collect();
    let users = [8, 80, 40, 0, 79];
    assert_eq!(ys.len(), users.len(), "{line}");
    for (i, a) in users.iter().enumerate() {
        for (j, z) in users.iter().enumerate() {
            if a > z {
                assert!(ys[i] < ys[j], "{a} above {z}: {ys:?}");
            }
        }
    }
    // Page load has no value on the quiet day: two lines, not a drop to 0.
    let load = card.split(r#"<svg class="tchart""#).nth(4).unwrap();
    let load = &load[..load.find("</svg>").unwrap()];
    assert_eq!(
        load.matches(r#"<polyline class="cur""#).count(),
        2,
        "{load}"
    );
    // The same numbers as a table, one row per day, "—" without a value.
    let table = between(&card[card.find(load).unwrap()..], "<table>", "</table>");
    assert_eq!(table.matches("<tr>").count(), users.len() + 1, "{table}");
    assert!(table.contains("—"), "{table}");
}

/// #1097: a share's curve has a band and its table the range; a count has
/// neither.
#[test]
fn a_share_is_drawn_with_the_band_of_its_range() {
    let b = full();
    let card = charts::trends("p1", &b, &[]).into_string();
    let charts: Vec<&str> = card.split(r#"<svg class="tchart""#).skip(1).collect();
    let (users, errors) = (charts[0], charts[1]);
    assert!(!users.contains(r#"class="band""#), "{users}");
    assert_eq!(errors.matches(r#"<polygon class="band""#).count(), 1);
    let day = b.curves.as_ref().unwrap().current()[0].error_range();
    assert!(errors.contains(&format!("({})", range_words(day.unwrap()))));
}

#[test]
fn the_trends_card_offers_one_metric_at_a_time_without_script() {
    let mut b = full();
    let html = page(&b);
    let card = between(&html, r#"id="trend-h""#, "</section>");
    // A radio per metric, the first checked, each with its chart but page
    // load, never measured here.
    assert_eq!(
        card.matches(r#"type="radio" name="trend""#).count(),
        4,
        "{card}"
    );
    assert_eq!(card.matches(" checked").count(), 1, "{card}");
    assert_eq!(card.matches(r#"<svg class="tchart""#).count(), 3, "{card}");
    for m in [
        "Active users",
        "Sessions with errors",
        "Task completion",
        "Page load",
    ] {
        assert!(card.contains(&format!(">{m}</label>")), "{m}: {card}");
    }
    // Each chart says what it shows in words, and its day cards are drawn
    // for the eye only (the table holds the same numbers).
    assert!(card.contains(r#"role="img" aria-label="Active users, last 10 days against the 10 days before. Ends at "#), "{card}");
    assert_eq!(card.matches(r#"<g class="hv">"#).count(), 3 * 10, "{card}");
    // Whole days, said so: the tiles' rolling window is not cut the same.
    assert!(card.contains("Whole days from midnight"), "{card}");
    // No page load was measured: the chart says so instead of a flat line.
    assert!(
        card.contains("No page load measured in these days."),
        "{card}"
    );
    // A period too long for a point a day says so.
    b.curves = None;
    if let Some(w) = b.window.as_mut() {
        w.days = 90;
    }
    let card = charts::trends("p1", &b, &[]).into_string();
    assert!(card.contains("up to 31 days"), "{card}");
    assert!(!card.contains("<svg"), "{card}");
}

/// A window that ended in the past is named by its own days, to the eye and
/// to a screen reader: they are not the last ones, and today is not in them.
#[test]
fn a_past_window_is_named_by_its_own_days() {
    let mut b = full();
    b.curves = Some(curves(7));
    for (label, said) in [
        (
            "From 2026-11-01 to 2026-11-07 (7 days)",
            "from 2026-11-01 to 2026-11-07 (7 days)",
        ),
        ("During V2-RC (7 days)", "during V2-RC (7 days)"),
    ] {
        b.window = Some(openlens_engine::BoardWindow {
            days: 7,
            label: label.into(),
            until: Some("2026-11-08 00:00".into()),
            ..openlens_engine::BoardWindow::default()
        });
        let card = charts::trends("p1", &b, &[]).into_string();
        let legend = between(&card, r#"class="legend""#, "</p>");
        assert!(legend.contains(label), "{legend}");
        assert!(legend.contains("The 7 days before"), "{legend}");
        assert!(
            card.contains(&format!(
                r#"aria-label="Active users, {said} against the 7 days before. "#
            )),
            "{card}"
        );
        let head = between(&card, "<thead>", "</thead>");
        assert!(head.contains(label), "{head}");
        // A day's card has no room for it.
        assert!(card.contains(">This period</text>"), "{card}");
        for wrong in ["Last 7 days", "last 7 days", "today"] {
            assert!(!card.contains(wrong), "{wrong}: {card}");
        }
        assert!(card.contains("Whole days from midnight"), "{card}");
    }
    // Data that start with the period have no days before it, and no line,
    // column or word for them.
    if let Some(c) = b.curves.as_mut() {
        c.series.drain(..7);
    }
    let card = charts::trends("p1", &b, &[]).into_string();
    assert!(
        !card.contains("before") && !card.contains(">Before<"),
        "{card}"
    );
    assert!(card.contains(", during V2-RC (7 days). Ends at "), "{card}");
    b.curves = Some(curves(7));
    // One that ends now holds today.
    if let Some(w) = b.window.as_mut() {
        w.until = None;
    }
    let card = charts::trends("p1", &b, &[]).into_string();
    assert!(
        card.contains("Last 7 days") && card.contains(", today so far."),
        "{card}"
    );
}

/// A line has no length on one day: a day with no value beside it is a dot,
/// in each of the two lines and in a tile's curve, and its band is as wide.
#[test]
fn a_day_alone_is_drawn_as_a_dot() {
    // The chart of a metric, without the days' cards that only hover shows.
    let drawn = |c: openlens_engine::Curves, metric: usize| {
        let b = Board {
            curves: Some(c),
            ..full()
        };
        let card = charts::trends("p1", &b, &[]).into_string();
        let chart = card.split(r#"<svg class="tchart""#).nth(metric + 1);
        let chart = chart.unwrap();
        chart[..chart.find(r#"<g class="hv">"#).unwrap()].to_owned()
    };
    let dots = |chart: &str| {
        [r#"<circle class="hc""#, r#"<circle class="hp""#].map(|c| chart.matches(c).count())
    };
    // A window of one day, and the day before.
    assert_eq!(dots(&drawn(curves(1), 0)), [1, 1]);
    let errors = drawn(curves(1), 1);
    assert_eq!(dots(&errors), [1, 1]);
    let from = r#"<polygon class="band" points=""#;
    let band = &between(&errors, from, r#""></polygon>"#)[from.len()..];
    let mut xs = band.split(' ').map(|p| p.split(',').next().unwrap());
    let first = xs.next().unwrap();
    assert!(xs.any(|x| x != first), "{band}");
    // A tool used every other day: no value has a neighbour.
    let mut c = curves(5);
    for (i, d) in c.series.iter_mut().enumerate() {
        d.lcp_p75 = (i % 2 == 0).then_some(1000.0 + i as f64);
    }
    assert_eq!(dots(&drawn(c.clone(), 3)), [2, 3]);
    // Days in a row are a line alone.
    assert_eq!(dots(&drawn(c, 0)), [0, 0]);

    let small = |points: &[Option<f64>]| {
        let svg = charts::sparkline(points, &[], 150.0, 30.0).into_string();
        svg.matches("<circle").count()
    };
    // The last value has its dot already.
    assert_eq!(small(&[Some(1.0), Some(2.0), Some(3.0)]), 1);
    assert_eq!(small(&[Some(1.0), None, Some(2.0), None, Some(3.0)]), 3);
}

/// The labels of an axis are the values of its lines: as far apart as the
/// lines are, whatever the step.
#[test]
fn the_labels_of_an_axis_are_evenly_spaced() {
    // 5, 10, 1 and 0.1 percent of the sessions have an error.
    for (sessions, errored) in [(20, 1), (20, 2), (100, 1), (1000, 1)] {
        let mut b = full();
        let mut c = curves(5);
        for d in &mut c.series {
            d.sessions = sessions;
            d.errored = errored;
        }
        b.curves = Some(c);
        let card = charts::trends("p1", &b, &[]).into_string();
        let chart = card.split(r#"<svg class="tchart""#).nth(2).unwrap();
        let chart = &chart[..chart.find("</svg>").unwrap()];
        let labels: Vec<f64> = chart
            .split(r#"<text x="36""#)
            .skip(1)
            .map(|t| {
                let text = &t[t.find('>').unwrap() + 1..t.find('<').unwrap()];
                text.trim_end_matches('%').parse().unwrap()
            })
            .collect();
        assert!(labels.len() > 2, "{chart}");
        let step = labels[1] - labels[0];
        assert!(step > 0.0, "{labels:?}");
        for w in labels.windows(2) {
            assert!((w[1] - w[0] - step).abs() < 1e-9, "{labels:?}");
        }
    }
}
