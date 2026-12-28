//! App outcomes (#1077, D-171): what the app is for, from the feature
//! map's `outcomes:`, and the features that serve each.
//!
//! Every reader that names a feature or a KPI names the outcomes behind it
//! through this module, so they all say the same: comparisons, next
//! actions, ticket drafts, release reports, a feature's context, the map's
//! overview and goals. Readers call the field `app_outcomes`, since a
//! ticket's `outcome` is its measured result. Without `outcomes:` in the
//! map, every function here returns nothing and every reader is as before.

use openlens_featuremap::{FeatureMap, Outcome};
use serde::{Deserialize, Serialize};

use crate::insights::found::kind_of;

/// An app outcome as a reader names it.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Named {
    /// Its key in the map.
    pub key: String,
    /// Its name, in the users' terms.
    pub name: String,
}

impl Named {
    fn of(o: &Outcome) -> Self {
        Self {
            key: o.key.clone(),
            name: o.name.clone(),
        }
    }
}

/// An app outcome with its measure and the features that serve it.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct Served {
    /// Its key in the map.
    pub key: String,
    /// Its name, in the users' terms.
    pub name: String,
    /// The KPI that measures it, as a goal names it.
    pub measure: String,
    /// The features that serve it, in map order: all of them, or those of
    /// the list asked about ([`served_by`]).
    pub features: Vec<String>,
}

/// The map grouped by app outcome, for its overview and its page.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct Grouped {
    /// Every outcome, in map order, with all the features that serve it
    /// (maybe none).
    pub outcomes: Vec<Served>,
    /// The features that serve no outcome, in map order.
    pub serving_none: Vec<String>,
}

/// The outcomes feature `key` serves (a former key counts), in map order.
#[must_use]
pub fn of_feature(m: &FeatureMap, key: &str) -> Vec<Named> {
    m.outcomes_of(key).into_iter().map(Named::of).collect()
}

/// The outcomes behind KPI `kpi`: those it measures, and those its
/// feature serves (`success:<feature>`, `feature_adoption:<feature>`),
/// each once, in map order.
#[must_use]
pub fn of_kpi(m: &FeatureMap, kpi: &str) -> Vec<Named> {
    let feature = kpi
        .strip_prefix("success:")
        .or_else(|| kpi.strip_prefix("feature_adoption:"));
    let served = feature.map(|f| m.outcomes_of(f)).unwrap_or_default();
    m.outcomes
        .iter()
        .filter(|o| o.measure == kpi || served.iter().any(|s| s.key == o.key))
        .map(Named::of)
        .collect()
}

/// The feature of map `m` a comparison (`insights`, by its kind and
/// subject) is about, when it is about one: the subject of those per
/// feature, the feature of `<role>:<feature>` and of `<feature>:<step>`,
/// the feature whose routes match the page of a recorded friction
/// (`<page>[:<element>]`, #961), and the one a thing unhappy sessions met
/// is on (#1085). None for a release, a flag, a vital, a route or an
/// error. A card's name from before 0.19 counts.
#[must_use]
pub fn card_feature<'a>(m: &'a FeatureMap, kind: &str, subject: &str) -> Option<&'a str> {
    let key = match kind_of(kind, subject) {
        "retention" | "last_place" | "finish" | "conversion" => subject,
        "role_use" => subject.rsplit_once(':').map_or(subject, |(_, f)| f),
        "funnel_step" => subject.split_once(':').map_or(subject, |(f, _)| f),
        // A recorded friction names a page; the longest page first, since
        // its element may hold a `:` too.
        "friction" => return on_page(m, subject),
        // What unhappy sessions have in common (#1085): a feature used, a
        // poor vital's feature or page (`vital:<name>:<place>`), or a
        // friction's page (`friction:<kind>:<page>[:<element>]`, the
        // longest page first).
        "unhappy" => match subject.split_once(':') {
            Some(("feature", key)) => key,
            Some(("vital", what)) => {
                let place = what.split_once(':').map_or(what, |(_, p)| p);
                if place.starts_with('/') {
                    return m.feature_for_path(place);
                }
                place
            }
            Some(("friction", what)) => {
                let page = what.split_once(':').map_or("", |(_, p)| p);
                return on_page(m, page);
            }
            _ => return None,
        },
        _ => return None,
    };
    m.features
        .iter()
        .find(|f| f.key == key || f.renamed_from.iter().any(|o| o == key))
        .map(|f| f.key.as_str())
}

/// The feature on the page of `<page>[:<element>]`: the longest page
/// first, since a page and an element may hold a `:`.
fn on_page<'a>(m: &'a FeatureMap, place: &str) -> Option<&'a str> {
    place
        .rmatch_indices(':')
        .map(|(i, _)| i)
        .chain(std::iter::once(place.len()))
        .find_map(|i| place.get(..i).and_then(|p| m.feature_for_path(p)))
}

/// The outcomes behind a comparison ([`card_feature`]).
#[must_use]
pub fn of_comparison(m: &FeatureMap, kind: &str, subject: &str) -> Vec<Named> {
    card_feature(m, kind, subject)
        .map(|f| of_feature(m, f))
        .unwrap_or_default()
}

/// The outcomes behind a finding of next actions or a ticket, by its kind
/// and subject as `tickets.draft` takes them: a comparison's feature
/// (`<kind>:<subject>`) and a map finding's feature
/// (`<finding kind>:<feature>`). A goal names those of its KPI
/// ([`of_kpi`]); errors, routes and releases name none.
#[must_use]
pub fn of_finding(m: &FeatureMap, kind: &str, subject: &str) -> Vec<Named> {
    match (kind, subject.split_once(':')) {
        ("insight", Some((k, s))) => of_comparison(m, k, s),
        ("map", Some((_, f))) => of_feature(m, f),
        ("retire", _) => of_feature(m, subject),
        _ => Vec::new(),
    }
}

/// The outcomes features `keys` serve (former keys count), each with the
/// ones of `keys` that serve it, in map order: a release's, for its
/// report.
#[must_use]
pub fn served_by<S: AsRef<str>>(m: &FeatureMap, keys: &[S]) -> Vec<Served> {
    let now: Vec<&str> = keys
        .iter()
        .filter_map(|k| m.current_key(k.as_ref()))
        .collect();
    m.outcomes
        .iter()
        .filter_map(|o| {
            let features: Vec<String> = m
                .features
                .iter()
                .filter(|f| now.contains(&f.key.as_str()) && f.serves.contains(&o.key))
                .map(|f| f.key.clone())
                .collect();
            (!features.is_empty()).then(|| Served {
                key: o.key.clone(),
                name: o.name.clone(),
                measure: o.measure.clone(),
                features,
            })
        })
        .collect()
}

/// Map `m` grouped by outcome; none when it declares no outcome.
#[must_use]
pub fn grouped(m: &FeatureMap) -> Option<Grouped> {
    if m.outcomes.is_empty() {
        return None;
    }
    let outcomes = m
        .outcomes
        .iter()
        .map(|o| Served {
            key: o.key.clone(),
            name: o.name.clone(),
            measure: o.measure.clone(),
            features: m
                .features
                .iter()
                .filter(|f| f.serves.contains(&o.key))
                .map(|f| f.key.clone())
                .collect(),
        })
        .collect();
    let serving_none = m
        .features
        .iter()
        .filter(|f| f.serves.is_empty())
        .map(|f| f.key.clone())
        .collect();
    Some(Grouped {
        outcomes,
        serving_none,
    })
}

/// The section a drafted ticket gives its outcomes, in Markdown; empty
/// without any.
#[must_use]
pub fn markdown(m: &FeatureMap, named: &[Named]) -> String {
    if named.is_empty() {
        return String::new();
    }
    let mut md = String::from("\n## App outcome\n\n");
    for n in named {
        let measure = m
            .outcomes
            .iter()
            .find(|o| o.key == n.key)
            .map(|o| o.measure.as_str())
            .unwrap_or_default();
        md.push_str(&format!(
            "- This serves **{}** (`{}`), measured by `{measure}`.\n",
            n.name, n.key
        ));
    }
    md
}

#[cfg(test)]
mod tests {
    use super::*;

    fn map() -> FeatureMap {
        openlens_featuremap::parse(
            "outcomes:\n  - key: reflect\n    name: People reflect on their day\n    measure: weekly_retention\n  - key: share\n    name: Coaches see progress\n    measure: success:share\nfeatures:\n  - key: write\n    name: Write\n    success: saved\n    serves: [reflect]\n    renamed_from: [editor]\n    entry: { routes: ['/entries/:id/edit'] }\n  - key: share\n    name: Share\n    success: shared\n    serves: [share]\n  - key: settings\n    name: Settings\n",
        )
        .map
        .unwrap()
    }

    /// Each comparison about a feature names that feature's outcomes,
    /// whatever its subject's shape, under its name of before 0.19 too;
    /// one about a flag names none.
    #[test]
    fn comparisons_name_the_outcomes_of_the_feature_they_are_about() {
        let m = map();
        let keys = |kind: &str, subject: &str| -> Vec<String> {
            of_comparison(&m, kind, subject)
                .into_iter()
                .map(|n| n.key)
                .collect()
        };
        assert_eq!(keys("retention", "write"), ["reflect"]);
        assert_eq!(keys("last_place", "editor"), ["reflect"], "former key");
        assert_eq!(keys("role_use", "coach:share"), ["share"]);
        assert_eq!(keys("funnel_step", "write:fill"), ["reflect"]);
        assert_eq!(keys("finish", "share"), ["share"]);
        assert_eq!(keys("friction", "/entries/42/edit"), ["reflect"]);
        assert!(keys("flag_value", "write").is_empty());
        // The names an action or a ticket recorded before 0.19 has.
        assert_eq!(keys("friction", "write"), ["reflect"]);
        assert_eq!(keys("stick_driver", "write"), ["reflect"]);
        assert_eq!(keys("churn_point", "editor"), ["reflect"], "former key");
        assert_eq!(keys("role_blind_spot", "unmatched:coach:share"), ["share"]);
        assert_eq!(keys("funnel_drop", "write:fill:section"), ["reflect"]);
        assert_eq!(
            keys("friction", "/entries/42/edit:button \"a:b\""),
            ["reflect"]
        );
        assert!(keys("friction", "/nowhere:x").is_empty());
        assert!(keys("flag_win", "write").is_empty());
        assert!(keys("stick_driver", "settings").is_empty(), "serves none");
        // What unhappy sessions have in common (#1085).
        assert_eq!(keys("unhappy", "feature:write"), ["reflect"]);
        assert_eq!(keys("unhappy", "vital:LCP:share"), ["share"]);
        assert_eq!(keys("unhappy", "vital:INP:/entries/7/edit"), ["reflect"]);
        assert_eq!(
            keys("unhappy", "friction:dead_click:/entries/7/edit:Save"),
            ["reflect"]
        );
        assert_eq!(
            keys("unhappy", "friction:u_turn:/entries/7/edit"),
            ["reflect"]
        );
        assert!(keys("unhappy", "error:boom @ app.js").is_empty());
    }

    /// A KPI names the outcomes it measures and those of its feature; a
    /// release names the outcomes of the features it touched only.
    #[test]
    fn kpis_and_releases_name_their_outcomes_once() {
        let m = map();
        let keys = |v: Vec<Named>| -> Vec<String> { v.into_iter().map(|n| n.key).collect() };
        assert_eq!(keys(of_kpi(&m, "weekly_retention")), ["reflect"]);
        assert_eq!(keys(of_kpi(&m, "success:share")), ["share"], "once");
        assert_eq!(keys(of_kpi(&m, "feature_adoption:write")), ["reflect"]);
        assert!(of_kpi(&m, "dau").is_empty());
        let touched = served_by(&m, &["editor", "settings"]);
        assert_eq!(touched.len(), 1);
        assert_eq!(touched[0].features, ["write"]);
        assert_eq!(grouped(&m).unwrap().serving_none, ["settings"]);
        assert!(grouped(&FeatureMap::default()).is_none());
    }

    /// The measures the map accepts are the KPIs a goal can target: a
    /// goal KPI added without its measure, or the reverse, fails here.
    #[test]
    fn map_measures_are_the_goal_kpis() {
        let mut kpis: Vec<&str> = crate::goals::KPIS
            .iter()
            .map(|k| k.0)
            .filter(|k| !crate::goals::RETIRED.contains(k))
            .collect();
        let mut measures = openlens_featuremap::MEASURES.to_vec();
        kpis.sort_unstable();
        measures.sort_unstable();
        assert_eq!(kpis, measures);
    }
}
