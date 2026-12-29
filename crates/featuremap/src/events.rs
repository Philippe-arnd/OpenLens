//! The map as the tracking plan (#1079, D-175): the custom events a
//! feature sends, with their properties. Agents declare them as they wire
//! the code; `features lint` checks that the code sends them, and map
//! health checks what really arrives: a declared event that stopped or
//! never came, a required property missing, a custom event nobody
//! declared. A feature's `success` and `steps`, and the map's
//! `churn_event`, count as declared without being repeated; an `events`
//! entry of the same name only adds its properties.

use std::collections::{HashMap, HashSet};

use serde::{Deserialize, Serialize};

use crate::{FeatureMap, Issue, err, warn};

/// Most events one feature declares.
pub const MAX_FEATURE_EVENTS: usize = 30;
/// Most events the map declares in all: each is a name in map health's
/// queries.
pub const MAX_EVENTS: usize = 300;
/// Most properties one event declares.
pub const MAX_PROPS: usize = 20;
/// Most distinct required property names in the map: each is one count
/// in map health's query.
pub const MAX_REQUIRED: usize = 50;
/// Longest property name, in characters.
pub const MAX_PROP_CHARS: usize = 64;

/// A custom event a feature sends, with its properties.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct DeclaredEvent {
    /// Its name, as the app sends it (`entry_tagged`).
    pub name: String,
    /// The properties it carries.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub props: Vec<String>,
    /// The properties every one of them must carry (a name here need not
    /// be repeated in `props`).
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub required: Vec<String>,
}

impl DeclaredEvent {
    /// Every property it declares: `props`, then the required ones not
    /// listed there.
    #[must_use]
    pub fn all_props(&self) -> Vec<&str> {
        let mut all: Vec<&str> = self.props.iter().map(String::as_str).collect();
        for r in &self.required {
            if !all.contains(&r.as_str()) {
                all.push(r);
            }
        }
        all
    }
}

/// Whether `p` is a property name the map takes: letters, digits, `_`,
/// `.` or `-`, 1 to [`MAX_PROP_CHARS`]. Such a name is written as is in
/// the stored JSON, so map health matches it exactly; OpenLens's own
/// `$` properties are not the app's to declare.
#[must_use]
pub fn valid_prop(p: &str) -> bool {
    !p.is_empty()
        && p.chars().count() <= MAX_PROP_CHARS
        && p.chars()
            .all(|c| c.is_ascii_alphanumeric() || matches!(c, '_' | '.' | '-'))
}

impl FeatureMap {
    /// Whether some feature lists its `events`: the tracking plan is
    /// checked only then, so a map without one reads as before.
    #[must_use]
    pub fn has_tracking_plan(&self) -> bool {
        self.features.iter().any(|f| !f.events.is_empty())
    }

    /// Every event the map names: each feature's `events`, `success` and
    /// `steps`, and the `churn_event`. A custom event outside them is
    /// undeclared.
    #[must_use]
    pub fn known_events(&self) -> HashSet<&str> {
        let mut known: HashSet<&str> = HashSet::new();
        for f in &self.features {
            known.extend(f.events.iter().map(|e| e.name.as_str()));
            known.extend(f.success.as_deref());
            known.extend(f.steps.iter().map(String::as_str));
        }
        known.extend(self.churn_event.as_deref());
        known
    }

    /// The declared events, in map order, each with its feature's key.
    pub fn declared_events(&self) -> impl Iterator<Item = (&str, &DeclaredEvent)> {
        self.features
            .iter()
            .flat_map(|f| f.events.iter().map(move |e| (f.key.as_str(), e)))
    }
}

/// The name of an event at `path` (`success`, `steps`, `churn_event`), as
/// the app sends it.
pub(crate) fn check_name(path: String, name: &str, v: &mut Vec<Issue>) {
    if name.trim().is_empty() || name.len() > 200 {
        v.push(err(path, "event names are 1-200 characters"));
    } else if name.trim() != name {
        v.push(err(
            path,
            format!(
                "no space around an event name: events are stored without it, so none would ever be `{name}`"
            ),
        ));
    }
}

/// The `events` of every feature: names, properties and the bounds.
pub(crate) fn validate(m: &FeatureMap, v: &mut Vec<Issue>) {
    let success_of: HashMap<&str, &str> = m
        .features
        .iter()
        .filter_map(|f| Some((f.success.as_deref()?, f.key.as_str())))
        .collect();
    let mut declared_by: HashMap<&str, &str> = HashMap::new();
    let mut required: HashSet<&str> = HashSet::new();
    let mut total = 0;
    for (i, f) in m.features.iter().enumerate() {
        let p = format!("features[{i}].events");
        total += f.events.len();
        if f.events.len() > MAX_FEATURE_EVENTS {
            v.push(err(
                p.clone(),
                format!(
                    "feature `{}` declares {} events: at most {MAX_FEATURE_EVENTS}; a feature that sends more is probably several features",
                    f.key,
                    f.events.len()
                ),
            ));
        }
        for (j, e) in f.events.iter().enumerate() {
            let q = format!("{p}[{j}]");
            let name = e.name.as_str();
            if name.trim() != name
                || name.is_empty()
                || name.chars().count() > 200
                || name.starts_with('$')
                || openlens_sqlgen::checked(name).is_err()
            {
                v.push(err(
                    format!("{q}.name"),
                    "an event the app sends with openlens.track(): 1-200 characters, no space around it, not starting with `$` (OpenLens's own events)",
                ));
                continue;
            }
            match declared_by.insert(name, f.key.as_str()) {
                Some(other) if other == f.key => v.push(err(
                    format!("{q}.name"),
                    format!("`{name}` is declared twice in `{}`", f.key),
                )),
                Some(other) => v.push(err(
                    format!("{q}.name"),
                    format!(
                        "`{name}` is also declared by `{other}`: an event belongs to one feature"
                    ),
                )),
                None => {}
            }
            if let Some(owner) = success_of.get(name).filter(|k| **k != f.key) {
                v.push(err(
                    format!("{q}.name"),
                    format!(
                        "`{name}` is the success event of `{owner}`: declare its properties there"
                    ),
                ));
            }
            if e.all_props().len() > MAX_PROPS {
                v.push(err(
                    format!("{q}.props"),
                    format!("at most {MAX_PROPS} properties per event, the required ones included"),
                ));
            }
            let mut seen = HashSet::new();
            for (k, list) in [("props", &e.props), ("required", &e.required)] {
                for (n, prop) in list.iter().enumerate() {
                    if !valid_prop(prop) {
                        v.push(err(
                            format!("{q}.{k}[{n}]"),
                            format!(
                                "`{prop}` is not a property name the map takes: letters, digits, `_`, `.` or `-`, 1-{MAX_PROP_CHARS} characters"
                            ),
                        ));
                    } else if k == "props" && !seen.insert(prop.as_str()) {
                        v.push(warn(
                            format!("{q}.props[{n}]"),
                            format!("`{prop}` is listed twice"),
                        ));
                    } else if k == "required" {
                        required.insert(prop.as_str());
                    }
                }
            }
        }
    }
    if total > MAX_EVENTS {
        v.push(err(
            "features",
            format!("the map declares {total} events: at most {MAX_EVENTS} in all"),
        ));
    }
    if required.len() > MAX_REQUIRED {
        v.push(err(
            "features",
            format!(
                "{} distinct required properties: at most {MAX_REQUIRED}; keep `required` for the properties the numbers depend on",
                required.len()
            ),
        ));
    }
}
