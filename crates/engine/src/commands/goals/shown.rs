//! What the Goals page shows of a KPI besides its value (#1337): its name in
//! the words of the feature map, its best value so far, and the order in
//! which the KPIs without a goal come.

use openlens_featuremap::FeatureMap;
use serde::Serialize;

use super::GoalChoice;
use crate::FullBoard;
use crate::goals;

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

/// The KPIs whose series has a point per release.
const BY_RELEASE: [&str; 5] = [
    "error_rate",
    "bounce_rate",
    "avg_secs",
    "task_completion",
    "performance",
];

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

/// The best point of `series`, the latest of two equal ones.
pub(super) fn best(kpi: &str, up: bool, series: &[(String, f64)], b: &FullBoard) -> Option<Best> {
    let (day, value) = series
        .iter()
        .reduce(|a, x| if goals::reached(x.1, a.1, up) { x } else { a })?;
    let on = |r: &&crate::ReleaseRow| r.first_seen.get(..10) == Some(day.as_str());
    let release = b
        .detail
        .releases
        .iter()
        .filter(|_| BY_RELEASE.contains(&kpi))
        .find(on)
        .map(|r| r.release.clone());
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
    #![allow(clippy::unwrap_used)]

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

    #[test]
    fn the_best_value_names_its_release_when_it_has_one() {
        let mut b = FullBoard::default();
        b.detail.releases = vec![crate::ReleaseRow {
            release: "v2".into(),
            first_seen: "2026-12-07 10:00:00".into(),
            ..crate::ReleaseRow::default()
        }];
        let series = [
            ("2026-11-30".to_owned(), 0.3),
            ("2026-12-07".to_owned(), 0.1),
        ];
        let low = best("error_rate", false, &series, &b).unwrap();
        assert_eq!((low.value, low.release.as_deref()), (0.1, Some("v2")));
        let high = best("error_rate", true, &series, &b).unwrap();
        assert_eq!((high.value, high.release), (0.3, None));
        // A week that starts on the day of a release is not that release.
        let week = best("churn", false, &series, &b).unwrap();
        assert_eq!((week.day.as_str(), week.release), ("2026-12-07", None));
        assert_eq!(best("churn", false, &[], &b), None);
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
