//! What the Goals page shows of a KPI besides its value (#1337): its name in
//! the words of the feature map, its best value so far, and the order in
//! which the KPIs without a goal come.

use openlens_featuremap::FeatureMap;
use serde::Serialize;

use super::GoalChoice;
use crate::goals::{self, ReleasePoint};

/// The best value of a KPI so far.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct Best {
    /// In KPI units.
    pub value: f64,
    /// Its day, or the first day of its week (YYYY-MM-DD).
    pub day: String,
    /// The release it was measured on, for a KPI read by release.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub release: Option<String>,
}

/// The KPIs of Home, in its order: they come first.
pub const HOME: [&str; 4] = ["churn", "error_rate", "performance", "active_people"];

/// `kpi` as people say it: a feature by its name of the map, not by its key.
/// Its label otherwise.
pub(super) fn name(kpi: &str, map: Option<&FeatureMap>) -> String {
    let feature = |prefix: &str| {
        let m = map?;
        let key = m.current_key(kpi.strip_prefix(prefix)?)?;
        m.features
            .iter()
            .find(|f| f.key == key)
            .map(|f| f.name.as_str())
    };
    if let Some(f) = feature("success:") {
        format!("{f}, finished")
    } else if let Some(f) = feature("feature_adoption:") {
        format!("Adoption of {f}")
    } else if let Some(f) = feature("not_great:") {
        format!("Not great answers on {f}")
    } else {
        goals::kpi_info(kpi).0
    }
}

/// The best point of `series`, the latest of two equal ones. `points` are the
/// releases it comes from, none for the weeks of another KPI: two releases of
/// one day are told apart by their value.
pub(super) fn best(up: bool, series: &[(String, f64)], points: &[ReleasePoint]) -> Option<Best> {
    let (day, value) = series
        .iter()
        .reduce(|a, x| if goals::reached(x.1, a.1, up) { x } else { a })?;
    let release = points
        .iter()
        .rev()
        .find(|p| p.day == *day && p.value.total_cmp(value).is_eq())
        .map(|p| p.release.clone());
    Some(Best {
        value: *value,
        day: day.clone(),
        release,
    })
}

/// `choices` in the order of the page: the KPIs of Home, then whether the
/// features are finished, the most used first, then the others. `uses` is
/// how often a feature was used.
pub(super) fn in_order(
    mut choices: Vec<GoalChoice>,
    uses: impl Fn(&str) -> i64,
) -> Vec<GoalChoice> {
    choices.sort_by_key(|c| {
        let home = HOME.iter().position(|k| *k == c.kpi);
        let feature = c.kpi.strip_prefix("success:");
        match (home, feature) {
            (Some(i), _) => (0, i as i64),
            (None, Some(f)) => (1, -uses(f)),
            (None, None) => (2, 0),
        }
    });
    choices
}

#[cfg(test)]
mod tests {
    use super::*;

    fn choice(kpi: &str) -> GoalChoice {
        GoalChoice {
            kpi: kpi.into(),
            ..GoalChoice::default()
        }
    }

    #[test]
    fn a_kpi_of_a_feature_is_said_with_its_name() {
        let map = openlens_featuremap::parse(
            "version: 1\nfeatures:\n  - key: checkout\n    name: Checkout\n    renamed_from: [pay]\n    success: paid\n    entry: { routes: ['/pay'] }\n",
        )
        .map
        .unwrap();
        for (kpi, said) in [
            ("success:checkout", "Checkout, finished"),
            ("success:pay", "Checkout, finished"),
            ("feature_adoption:checkout", "Adoption of Checkout"),
            ("not_great:checkout", "Not great answers on Checkout"),
            ("success:gone", "Success rate of gone"),
            ("churn", "Churn"),
        ] {
            assert_eq!(name(kpi, Some(&map)), said);
        }
        assert_eq!(name("success:checkout", None), "Success rate of checkout");
    }

    /// A release seen first on `day`, with this share of sessions with errors.
    fn row(release: &str, day: &str, error_rate: f64) -> crate::ReleaseRow {
        crate::ReleaseRow {
            release: release.into(),
            first_seen: format!("{day} 10:00:00"),
            sessions: 100,
            error_rate,
            ..crate::ReleaseRow::default()
        }
    }

    #[test]
    fn the_best_value_names_its_release_when_it_has_one() {
        let mut b = crate::FullBoard::default();
        // The newest first. Two came on the same day.
        b.detail.releases = vec![
            row("v1.2.1", "2026-12-07", 0.05),
            row("v1.2", "2026-12-07", 0.01),
            row("v1.1", "2026-11-30", 0.3),
        ];
        let w = goals::Weekly::default();
        let (_, series) = goals::kpi_values_with(&b, &w, "error_rate");
        let points = goals::release_points(&b, &w, "error_rate");
        let low = best(false, &series, &points).unwrap();
        assert_eq!((low.value, low.release.as_deref()), (0.01, Some("v1.2")));
        let high = best(true, &series, &points).unwrap();
        assert_eq!((high.value, high.release.as_deref()), (0.3, Some("v1.1")));
        // A week that starts on the day of a release is not that release.
        let points = goals::release_points(&b, &w, "churn");
        let week = best(false, &[("2026-12-07".to_owned(), 0.05)], &points).unwrap();
        assert_eq!((week.day.as_str(), week.release), ("2026-12-07", None));
        assert_eq!(best(false, &[], &[]), None);
    }

    /// What moved a goal names the release too, not the other of that day.
    #[test]
    fn two_releases_of_one_day_each_moved_the_goal_by_their_own() {
        let mut b = crate::FullBoard::default();
        b.detail.releases = vec![
            row("v1.2.1", "2026-12-07", 0.05),
            row("v1.2", "2026-12-07", 0.01),
            row("v1.1", "2026-11-30", 0.3),
        ];
        let goal: goals::Goal = serde_json::from_value(serde_json::json!({
            "id": "g1", "kpi": "error_rate", "target": 0.02, "up": false,
            "deadline": "2027-01-31", "baseline": 0.3, "created": "2026-12-01",
        }))
        .unwrap();
        let moves = goals::movers(&b, &goal);
        let moves: Vec<_> = moves.iter().map(|m| (m.release.as_str(), m.good)).collect();
        assert_eq!(moves, [("v1.2", true), ("v1.2.1", false)]);
    }

    #[test]
    fn the_measures_of_home_come_first_then_the_most_used_features() {
        let uses = |key: &str| if key == "checkout" { 90 } else { 5 };
        let all = [
            "bounce_rate",
            "error_rate",
            "active_people",
            "success:search",
            "success:checkout",
            "churn",
        ];
        let sorted = in_order(all.map(choice).into(), uses);
        let keys: Vec<&str> = sorted.iter().map(|c| c.kpi.as_str()).collect();
        assert_eq!(
            keys,
            [
                "churn",
                "error_rate",
                "active_people",
                "success:checkout",
                "success:search",
                "bounce_rate"
            ]
        );
    }
}
