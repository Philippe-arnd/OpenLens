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
