//! The feature map (`openlens.features.yaml`): parsing, validation, role
//! matching, route matching and the SQL expressions the engine uses to
//! resolve raw events into canonical roles and features.
//!
//! The map is the only project configuration (D-014). An agent writes it
//! while wiring the app (docs/agents/wire.md), so validation errors are
//! written for that agent: each one names the path and says how to fix it.
//!
//! Layer: L2 (see `docs/architecture.md`).

mod paths;
mod resolver;
pub use paths::{
    MAX_CHANGED_FILES, MAX_FILE_PATH_LEN, MAX_GLOB_CHECKS, MAX_PATH_LEN, MAX_PATHS, Touched,
    TouchedFeature, check_code_path, code_path_matches, touched_features,
};
pub use resolver::Resolver;

use serde::{Deserialize, Serialize};

/// Largest accepted map, in bytes.
pub const MAX_BYTES: usize = 256 * 1024;
/// Maximum features in a map.
pub const MAX_FEATURES: usize = 500;
/// Maximum roles in a map.
pub const MAX_ROLES: usize = 50;
/// Maximum plans in a map (#712).
pub const MAX_PLANS: usize = 50;
/// Maximum app outcomes in a map (#1077, D-171): the few changes the app
/// exists to make, not a list of metrics.
pub const MAX_OUTCOMES: usize = 20;
/// Default churn window, in days.
pub const DEFAULT_CHURN_DAYS: u32 = 14;

/// The KPIs an app outcome can be measured by (#1077, D-171): the keys a
/// goal can target (the engine's goal KPIs, retired ones left out; a test
/// there keeps both lists equal), besides `success:<feature>` and
/// `feature_adoption:<feature>` for the features of the map.
pub const MEASURES: &[&str] = &[
    "error_rate",
    "bounce_rate",
    "avg_secs",
    "task_completion",
    "stickiness",
    "dau",
    "mau",
    "lcp_p75",
    "inp_p75",
    "cls_p75",
    "revenue",
    "paid_conversion",
    "signup_rate",
    "weekly_retention",
];

/// A parsed feature map.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct FeatureMap {
    /// Format version (1).
    #[serde(default = "one")]
    pub version: u32,
    /// Days without activity after which a user counts as churned.
    #[serde(default)]
    pub churn_after_days: Option<u32>,
    /// Optional (#269, D-019): the event an explicit cancel sends
    /// (`subscription_cancelled`). A user who sends it counts as churned at
    /// once, without waiting for the window.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub churn_event: Option<String>,
    /// Canonical roles, in priority order (first match wins).
    #[serde(default)]
    pub roles: Vec<Role>,
    /// Optional (#712, D-113): the plans the app sells, lowest first. Without
    /// it, plan changes are still kept on raw values, but upgrades,
    /// downgrades and paid or free are unknown and not shown.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub plans: Vec<Plan>,
    /// Optional (#1077, D-171): what the app is for, each outcome with the
    /// KPI that measures it. Features name the ones they move in `serves`.
    /// Shown to people as *App outcomes*.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub outcomes: Vec<Outcome>,
    /// Declared features.
    #[serde(default)]
    pub features: Vec<Feature>,
    /// Optional: the currency revenue is shown in, and fixed rates to
    /// convert others into it (#231). Without it, each currency is shown
    /// on its own and nothing is summed across currencies.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub revenue: Option<RevenueSettings>,
}

/// How revenue is shown (#231).
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct RevenueSettings {
    /// ISO 4217 code of the display currency (`EUR`).
    pub currency: String,
    /// Units of the display currency for one unit of another (`USD: 0.92`).
    #[serde(default)]
    pub rates: std::collections::BTreeMap<String, f64>,
}

fn one() -> u32 {
    1
}

/// A canonical role and the raw values that map to it.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Role {
    /// Canonical key, e.g. `admin`.
    pub key: String,
    /// Raw values: exact (case-insensitive) or with `*` wildcards.
    #[serde(rename = "match")]
    pub matches: Vec<String>,
}

/// A plan and the raw values that map to it (#712, D-113). Plans are listed
/// lowest first: a move to a later plan is an upgrade, to an earlier one a
/// downgrade.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Plan {
    /// Canonical key, e.g. `pro`.
    pub key: String,
    /// Raw values: exact (case-insensitive) or with `*` wildcards.
    #[serde(rename = "match")]
    pub matches: Vec<String>,
    /// Whether users on this plan pay (default true). A free plan says
    /// `paid: false`: nothing is guessed from its name.
    #[serde(default = "paid_default")]
    pub paid: bool,
}

fn paid_default() -> bool {
    true
}

/// An app outcome (#1077, D-171): a change the app exists to make in its
/// users' lives or work, in their terms, and the KPI that measures it.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Outcome {
    /// Stable key, e.g. `daily-reflection`.
    pub key: String,
    /// In the users' terms: `People reflect on their day, most days`.
    pub name: String,
    /// The KPI that measures it, as a goal names it: one of [`MEASURES`],
    /// `success:<feature>` or `feature_adoption:<feature>`.
    pub measure: String,
}

/// A declared feature.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Feature {
    /// Stable key, e.g. `export-pdf`.
    pub key: String,
    /// Display name.
    pub name: String,
    /// One line: why the feature exists.
    #[serde(default)]
    pub purpose: Option<String>,
    /// Owner (team or person).
    #[serde(default)]
    pub owner: Option<String>,
    /// The app outcomes it moves (#1077, D-171): keys of the map's
    /// `outcomes`.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub serves: Vec<String>,
    /// Where the feature starts.
    #[serde(default)]
    pub entry: Entry,
    /// Expected steps inside the feature (event names), optional.
    #[serde(default)]
    pub steps: Vec<String>,
    /// Event that means "the user got value".
    #[serde(default)]
    pub success: Option<String>,
    /// Optional group shown on the board and the map (one level, e.g.
    /// `Writing`), #240.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub area: Option<String>,
    /// Features a user normally uses before this one (keys), #240: the
    /// adoption ladder and the map health check them against usage.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub requires: Vec<String>,
    /// Former keys of this feature (#240): events still tagged with an old
    /// key count for this one, so a rename keeps the history.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub renamed_from: Vec<String>,
    /// The feature's key actions on the server (#594): `METHOD /route`
    /// as the server SDK reports it (`POST /api/auth/sign-in`). A
    /// regression of one is named in the release verdict, and its alert is
    /// urgent.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub server: Vec<String>,
    /// The feature's code paths (#576, D-092): globs relative to the
    /// repository root (`src/export/**`), kept current by the app's agents.
    /// A release's changed files matched against them give the features it
    /// touched ([`touched_features`]).
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub paths: Vec<String>,
}

/// Entry points of a feature.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Entry {
    /// Route patterns: `/entries/:id/edit`, `/insights`, `/docs/*`.
    #[serde(default)]
    pub routes: Vec<String>,
    /// CSS selectors (informational; the SDK reports `data-feature`).
    #[serde(default)]
    pub selectors: Vec<String>,
    /// Explicit SDK calls (informational).
    #[serde(default)]
    pub calls: Vec<String>,
}

/// A problem found in a map.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct Issue {
    /// `error` (map refused), `warning` (accepted, but fix it) or `info`
    /// (accepted, worth a look; #1077).
    pub level: &'static str,
    /// Where, e.g. `features[2].success`.
    pub path: String,
    /// What is wrong and how to fix it.
    pub message: String,
}

/// Result of [`parse`].
#[derive(Debug, Clone)]
pub struct Parsed {
    /// The map, when there is no error.
    pub map: Option<FeatureMap>,
    /// Errors and warnings.
    pub issues: Vec<Issue>,
}

fn err(path: impl Into<String>, message: impl Into<String>) -> Issue {
    Issue {
        level: "error",
        path: path.into(),
        message: message.into(),
    }
}
fn warn(path: impl Into<String>, message: impl Into<String>) -> Issue {
    Issue {
        level: "warning",
        path: path.into(),
        message: message.into(),
    }
}
fn info(path: impl Into<String>, message: impl Into<String>) -> Issue {
    Issue {
        level: "info",
        path: path.into(),
        message: message.into(),
    }
}

/// Is this a valid key: 1–64 chars of `[a-z0-9-_]`, starting with a letter or digit?
pub fn valid_key(k: &str) -> bool {
    !k.is_empty()
        && k.len() <= 64
        && k.bytes()
            .all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || b == b'-' || b == b'_')
        && k.bytes().next().is_some_and(|b| b.is_ascii_alphanumeric())
}

/// A map as YAML, the format [`parse`] reads (comments are not kept).
pub fn to_yaml(m: &FeatureMap) -> Result<String, String> {
    serde_norway::to_string(m).map_err(|e| e.to_string())
}

/// Parse and validate a map. Never panics on any input.
pub fn parse(src: &str) -> Parsed {
    if src.len() > MAX_BYTES {
        return Parsed {
            map: None,
            issues: vec![err(
                "",
                format!(
                    "the map is larger than {MAX_BYTES} bytes; keep it to the features a PM cares about"
                ),
            )],
        };
    }
    let map: FeatureMap = match serde_norway::from_str(src) {
        Ok(m) => m,
        Err(e) => {
            return Parsed {
                map: None,
                issues: vec![err(
                    "",
                    format!("not a valid feature map: {e}. See /agents.md for the format"),
                )],
            };
        }
    };
    let issues = validate(&map);
    let ok = !issues.iter().any(|i| i.level == "error");
    Parsed {
        map: ok.then_some(map),
        issues,
    }
}

/// Validate a map already deserialized.
pub fn validate(m: &FeatureMap) -> Vec<Issue> {
    let mut v = Vec::new();
    if m.version != 1 {
        v.push(err("version", "only version 1 exists; set `version: 1`"));
    }
    if let Some(d) = m.churn_after_days
        && !(1..=365).contains(&d)
    {
        v.push(err(
            "churn_after_days",
            "must be between 1 and 365 (default 14)",
        ));
    }
    if let Some(e) = &m.churn_event
        && (e.trim().is_empty() || e.len() > 200)
    {
        v.push(err("churn_event", "event names are 1-200 characters"));
    }
    if let Some(r) = &m.revenue {
        let code = |c: &str| c.len() == 3 && c.bytes().all(|b| b.is_ascii_uppercase());
        if !code(&r.currency) {
            v.push(err(
                "revenue.currency",
                "an ISO 4217 code in capitals, like EUR or USD",
            ));
        }
        for (k, rate) in &r.rates {
            if !code(k) || !rate.is_finite() || *rate <= 0.0 {
                v.push(err(
                    format!("revenue.rates.{k}"),
                    "a currency code and a positive rate (display units for one unit of it)",
                ));
            }
        }
    }
    if m.roles.len() > MAX_ROLES {
        v.push(err(
            "roles",
            format!("at most {MAX_ROLES} roles; group raw values under fewer canonical roles"),
        ));
    }
    if m.features.len() > MAX_FEATURES {
        v.push(err("features", format!("at most {MAX_FEATURES} features")));
    }
    plans(m, &mut v);
    if m.roles.is_empty() {
        v.push(warn("roles", "no roles declared: every KPI is split by role, so list the app's roles and the raw values that map to them"));
    }
    let mut seen = std::collections::HashSet::new();
    for (i, r) in m.roles.iter().enumerate() {
        let p = format!("roles[{i}]");
        if !valid_key(&r.key) {
            v.push(err(
                format!("{p}.key"),
                format!(
                    "`{}` is not a valid key: use lowercase letters, digits, `-` or `_`",
                    r.key
                ),
            ));
        }
        if !seen.insert(r.key.clone()) {
            v.push(err(
                format!("{p}.key"),
                format!("role `{}` is declared twice", r.key),
            ));
        }
        if r.matches.is_empty() {
            v.push(err(
                format!("{p}.match"),
                "list at least one raw value sent by identify(), e.g. [\"owner\", \"admin\"]",
            ));
        }
        for (j, mv) in r.matches.iter().enumerate() {
            if mv.trim().is_empty() || mv.len() > 200 {
                v.push(err(
                    format!("{p}.match[{j}]"),
                    "values must be 1-200 characters",
                ));
            }
        }
    }
    let mut keys = std::collections::HashSet::new();
    for (i, f) in m.features.iter().enumerate() {
        let p = format!("features[{i}]");
        if !valid_key(&f.key) {
            v.push(err(format!("{p}.key"), format!("`{}` is not a valid key: use lowercase letters, digits, `-` or `_` (the same value as data-feature)", f.key)));
        }
        if !keys.insert(f.key.clone()) {
            v.push(err(
                format!("{p}.key"),
                format!("feature `{}` is declared twice", f.key),
            ));
        }
        if f.name.trim().is_empty() || f.name.len() > 120 {
            v.push(err(
                format!("{p}.name"),
                "give the feature a human name (1-120 characters)",
            ));
        }
        match &f.success {
            None => v.push(warn(format!("{p}.success"), "no success event: say which event means the user got value (e.g. `entry_saved`), and track it with openlens.track() if the app does not emit it")),
            Some(s) if s.trim().is_empty() || s.len() > 200 => v.push(err(format!("{p}.success"), "event names are 1-200 characters")),
            _ => {}
        }
        if let Some(a) = &f.area
            && (a.trim().is_empty() || a.chars().count() > 60 || a.chars().any(char::is_control))
        {
            v.push(err(
                format!("{p}.area"),
                "an area is a short name (1-60 characters), one level: `Writing`, not `Writing/Editor`",
            ));
        }
        for (j, old) in f.renamed_from.iter().enumerate() {
            if !valid_key(old) {
                v.push(err(
                    format!("{p}.renamed_from[{j}]"),
                    format!("`{old}` is not a valid key"),
                ));
            }
        }
        if f.entry.routes.is_empty() && f.entry.selectors.is_empty() && f.entry.calls.is_empty() {
            v.push(warn(format!("{p}.entry"), format!("no entry point: add a route, or put data-feature=\"{}\" on the feature's main control", f.key)));
        }
        for (j, r) in f.server.iter().enumerate() {
            let mut parts = r.split_whitespace();
            let ok = matches!(
                (parts.next(), parts.next(), parts.next()),
                (Some(m), Some(path), None)
                    if (1..=10).contains(&m.len())
                        && m.chars().all(|c| c.is_ascii_alphabetic())
                        && path.starts_with('/')
                        && path.len() <= 300
                        && !path.chars().any(|c| c == '\'' || c == '\\' || c == '"')
            );
            if !ok {
                v.push(err(
                    format!("{p}.server[{j}]"),
                    "a key action is `METHOD /route` as the server SDK reports it: `POST /api/auth/sign-in`",
                ));
            }
        }
        if f.paths.len() > MAX_PATHS {
            v.push(err(
                format!("{p}.paths"),
                format!(
                    "feature `{}` lists {} code paths: at most {MAX_PATHS}; use `**` to cover a folder (`src/export/**`)",
                    f.key,
                    f.paths.len()
                ),
            ));
        }
        for (j, g) in f.paths.iter().enumerate() {
            if let Err(why) = check_code_path(g) {
                v.push(err(
                    format!("{p}.paths[{j}]"),
                    format!("feature `{}`: {why}", f.key),
                ));
            }
        }
        for (j, r) in f.entry.routes.iter().enumerate() {
            if !r.starts_with('/')
                || r.len() > 300
                || r.chars()
                    .any(|c| c.is_whitespace() || c == '\'' || c == '\\')
            {
                v.push(err(format!("{p}.entry.routes[{j}]"), "routes start with `/`, use `:param` or `*` for variable parts, and contain no spaces or quotes"));
            }
        }
    }
    relations(m, &keys, &mut v);
    outcomes(m, &mut v);
    // Every value below goes into the board's queries (#310): one rule.
    // (Routes have their own, stricter one above: no quote at all.)
    let mut in_sql: Vec<(String, &str)> = Vec::new();
    for (i, r) in m.roles.iter().enumerate() {
        in_sql.push((format!("roles[{i}].key"), &r.key));
        for (j, x) in r.matches.iter().enumerate() {
            in_sql.push((format!("roles[{i}].matches[{j}]"), x));
        }
    }
    for (i, pl) in m.plans.iter().enumerate() {
        in_sql.push((format!("plans[{i}].key"), &pl.key));
        for (j, x) in pl.matches.iter().enumerate() {
            in_sql.push((format!("plans[{i}].match[{j}]"), x));
        }
    }
    for (i, f) in m.features.iter().enumerate() {
        in_sql.push((format!("features[{i}].key"), &f.key));
        for (j, x) in f.renamed_from.iter().enumerate() {
            in_sql.push((format!("features[{i}].renamed_from[{j}]"), x));
        }
        if let Some(x) = &f.success {
            in_sql.push((format!("features[{i}].success"), x));
        }
    }
    for (path, value) in in_sql {
        if openlens_sqlgen::checked(value).is_err() {
            v.push(err(path, "1-200 characters, with no control character"));
        }
    }
    v
}

/// The `plans:` section (#712, D-113): keys, match values, and the order
/// (free plans first, since plans go from lowest to highest).
fn plans(m: &FeatureMap, v: &mut Vec<Issue>) {
    if m.plans.len() > MAX_PLANS {
        v.push(err(
            "plans",
            format!("at most {MAX_PLANS} plans; group raw values under fewer canonical plans"),
        ));
    }
    let mut seen = std::collections::HashSet::new();
    let mut paid_before: Option<&str> = None;
    for (i, pl) in m.plans.iter().enumerate() {
        let p = format!("plans[{i}]");
        if !valid_key(&pl.key) {
            v.push(err(
                format!("{p}.key"),
                format!(
                    "`{}` is not a valid key: use lowercase letters, digits, `-` or `_`",
                    pl.key
                ),
            ));
        }
        if !seen.insert(pl.key.as_str()) {
            v.push(err(
                format!("{p}.key"),
                format!("plan `{}` is declared twice", pl.key),
            ));
        }
        if pl.matches.is_empty() {
            v.push(err(
                format!("{p}.match"),
                "list at least one raw plan value sent by identify(), e.g. [\"pro\", \"pro_yearly\"]",
            ));
        }
        for (j, mv) in pl.matches.iter().enumerate() {
            if mv.trim().is_empty() || mv.len() > 200 {
                v.push(err(
                    format!("{p}.match[{j}]"),
                    "values must be 1-200 characters",
                ));
            }
        }
        match (pl.paid, paid_before) {
            (true, None) => paid_before = Some(pl.key.as_str()),
            (false, Some(before)) => v.push(warn(
                format!("{p}.paid"),
                format!(
                    "free plan `{}` comes after paid plan `{before}`: plans go from lowest to highest, so list free plans first",
                    pl.key
                ),
            )),
            _ => {}
        }
    }
}

/// Features listed by name in one `info` issue, at most.
const LISTED: usize = 10;

/// The `outcomes:` section and the features' `serves` (#1077, D-171):
/// keys, names and measures; `serves` naming declared outcomes; a warning
/// for an outcome no feature serves, and one `info` issue for the features
/// that serve none (plumbing may, so it is not a warning).
fn outcomes(m: &FeatureMap, v: &mut Vec<Issue>) {
    if m.outcomes.len() > MAX_OUTCOMES {
        v.push(err(
            "outcomes",
            format!(
                "at most {MAX_OUTCOMES} outcomes: keep the few changes the app exists to make, not every metric"
            ),
        ));
    }
    let mut seen = std::collections::HashSet::new();
    for (i, o) in m.outcomes.iter().enumerate() {
        let p = format!("outcomes[{i}]");
        if !valid_key(&o.key) {
            v.push(err(
                format!("{p}.key"),
                format!(
                    "`{}` is not a valid key: use lowercase letters, digits, `-` or `_`",
                    o.key
                ),
            ));
        }
        if !seen.insert(o.key.as_str()) {
            v.push(err(
                format!("{p}.key"),
                format!("outcome `{}` is declared twice", o.key),
            ));
        }
        if o.name.trim().is_empty()
            || o.name.chars().count() > 120
            || o.name.chars().any(char::is_control)
        {
            v.push(err(
                format!("{p}.name"),
                "say it in the users' terms, 1-120 characters: `People reflect on their day, most days`",
            ));
        }
        if let Err(why) = check_measure(m, &o.measure) {
            v.push(err(format!("{p}.measure"), why));
        }
    }
    for (i, f) in m.features.iter().enumerate() {
        let mut mine = std::collections::HashSet::new();
        for (j, s) in f.serves.iter().enumerate() {
            let p = format!("features[{i}].serves[{j}]");
            if !seen.contains(s.as_str()) {
                v.push(err(
                    p,
                    format!("no outcome `{s}`: list keys of the map's `outcomes:`"),
                ));
            } else if !mine.insert(s.as_str()) {
                v.push(err(p, format!("`{s}` is listed twice")));
            }
        }
    }
    for (i, o) in m.outcomes.iter().enumerate() {
        if !m.features.iter().any(|f| f.serves.contains(&o.key)) {
            v.push(warn(
                format!("outcomes[{i}]"),
                format!(
                    "no feature serves `{}`: add it to the `serves` of the features that move it",
                    o.key
                ),
            ));
        }
    }
    if m.outcomes.is_empty() {
        return;
    }
    let none: Vec<&str> = m
        .features
        .iter()
        .filter(|f| f.serves.is_empty())
        .map(|f| f.key.as_str())
        .collect();
    if !none.is_empty() {
        let more = none.len().saturating_sub(LISTED);
        let names = none
            .iter()
            .take(LISTED)
            .copied()
            .collect::<Vec<_>>()
            .join(", ");
        v.push(info(
            "features",
            format!(
                "{} feature(s) serve no outcome: {names}{}. Fine for plumbing; otherwise add the outcome each one moves to its `serves`",
                none.len(),
                if more > 0 { format!(" and {more} more") } else { String::new() }
            ),
        ));
    }
}

/// Whether `measure` is a KPI OpenLens computes for map `m` (#1077,
/// D-171): one of [`MEASURES`], `success:<feature>` for a feature with a
/// success event, or `feature_adoption:<feature>`. Why not, in words that
/// list the valid ones. Only the key is checked: a KPI may still have no
/// value yet (revenue before any amount, for one), which readers say.
///
/// # Errors
/// Why `measure` is not one.
pub fn check_measure(m: &FeatureMap, measure: &str) -> Result<(), String> {
    if MEASURES.contains(&measure) {
        return Ok(());
    }
    let feature = |key: &str| m.features.iter().find(|f| f.key == key);
    if let Some(k) = measure.strip_prefix("success:") {
        return match feature(k) {
            Some(f) if f.success.is_some() => Ok(()),
            Some(_) => Err(format!(
                "`{k}` declares no success event, so `success:{k}` has no value: add its `success:` or pick another measure"
            )),
            None => Err(format!("there is no feature `{k}` in this map")),
        };
    }
    if let Some(k) = measure.strip_prefix("feature_adoption:") {
        return match feature(k) {
            Some(_) => Ok(()),
            None => Err(format!("there is no feature `{k}` in this map")),
        };
    }
    if measure == "tasks_per_session" {
        return Err(
            "tasks per session is shown, not judged (D-165): measure `task_completion` instead"
                .into(),
        );
    }
    Err(format!(
        "`{measure}` is not a KPI OpenLens computes; use one of {}, `success:<feature>` or `feature_adoption:<feature>`",
        MEASURES
            .iter()
            .map(|k| format!("`{k}`"))
            .collect::<Vec<_>>()
            .join(", ")
    ))
}

/// `requires` and `renamed_from` across features: unknown keys, a feature
/// requiring itself, cycles, and a former key still in use (#240).
fn relations(m: &FeatureMap, keys: &std::collections::HashSet<String>, v: &mut Vec<Issue>) {
    let mut former = std::collections::HashMap::new();
    for (i, f) in m.features.iter().enumerate() {
        let p = format!("features[{i}]");
        for (j, r) in f.requires.iter().enumerate() {
            if r == &f.key {
                v.push(err(
                    format!("{p}.requires[{j}]"),
                    "a feature cannot require itself",
                ));
            } else if !keys.contains(r) {
                v.push(err(
                    format!("{p}.requires[{j}]"),
                    format!("no feature `{r}`: list keys of features declared in this map"),
                ));
            }
        }
        for (j, old) in f.renamed_from.iter().enumerate() {
            if keys.contains(old) {
                v.push(err(
                    format!("{p}.renamed_from[{j}]"),
                    format!("`{old}` is still the key of a feature: a former key cannot be in use"),
                ));
            } else if let Some(other) = former.insert(old.clone(), f.key.clone()) {
                v.push(err(
                    format!("{p}.renamed_from[{j}]"),
                    format!("`{old}` is already listed as a former key of `{other}`"),
                ));
            }
        }
    }
    // Cycles: depth-first search over `requires`.
    let idx: std::collections::HashMap<&str, usize> = m
        .features
        .iter()
        .enumerate()
        .map(|(i, f)| (f.key.as_str(), i))
        .collect();
    // 0 = unseen, 1 = on the stack, 2 = done.
    let mut state = vec![0u8; m.features.len()];
    for start in 0..m.features.len() {
        if state[start] != 0 {
            continue;
        }
        let mut stack = vec![(start, 0usize)];
        state[start] = 1;
        while let Some(&(node, next)) = stack.last() {
            let f = &m.features[node];
            if let Some(r) = f.requires.get(next) {
                if let Some(top) = stack.last_mut() {
                    top.1 += 1;
                }
                let Some(&t) = idx.get(r.as_str()) else {
                    continue;
                };
                match state[t] {
                    0 => {
                        state[t] = 1;
                        stack.push((t, 0));
                    }
                    1 if t != node => {
                        v.push(err(
                            format!("features[{t}].requires"),
                            format!(
                                "`requires` makes a loop through `{}` and `{}`: a ladder goes one way",
                                m.features[t].key, f.key
                            ),
                        ));
                    }
                    _ => {}
                }
            } else {
                state[node] = 2;
                stack.pop();
            }
        }
    }
}

/// Glob match with `*`, case-insensitive.
fn glob(pattern: &str, value: &str) -> bool {
    let p: Vec<char> = pattern.to_lowercase().chars().collect();
    let s: Vec<char> = value.to_lowercase().chars().collect();
    let (mut pi, mut si, mut star, mut mark) = (0usize, 0usize, None::<usize>, 0usize);
    while si < s.len() {
        if pi < p.len() && p[pi] != '*' && p[pi] == s[si] {
            pi += 1;
            si += 1;
        } else if pi < p.len() && p[pi] == '*' {
            star = Some(pi);
            mark = si;
            pi += 1;
        } else if let Some(st) = star {
            pi = st + 1;
            mark += 1;
            si = mark;
        } else {
            return false;
        }
    }
    while pi < p.len() && p[pi] == '*' {
        pi += 1;
    }
    pi == p.len()
}

impl FeatureMap {
    /// Canonical role for a raw value (first matching role wins).
    pub fn resolve_role(&self, raw: &str) -> Option<&str> {
        self.roles
            .iter()
            .find(|r| r.matches.iter().any(|m| glob(m.trim(), raw.trim())))
            .map(|r| r.key.as_str())
    }

    /// The plan a raw value belongs to and its rank (0 is the lowest): the
    /// first plan, in map order, with a matching value (#712).
    pub fn resolve_plan(&self, raw: &str) -> Option<(usize, &Plan)> {
        self.plans
            .iter()
            .enumerate()
            .find(|(_, p)| p.matches.iter().any(|m| glob(m.trim(), raw.trim())))
    }

    /// The canonical plan of a raw value: its key, or `unmatched:<raw>`
    /// when no plan of the map matches it (a plan gap, like a role gap).
    pub fn canonical_plan(&self, raw: &str) -> String {
        match self.resolve_plan(raw) {
            Some((_, p)) => p.key.clone(),
            None => format!("unmatched:{raw}"),
        }
    }

    /// A move from the raw plan `from` to the raw plan `to` (#712, D-113):
    /// `Some(true)` an upgrade (free to paid, else a higher plan in the
    /// map's order), `Some(false)` a downgrade (the reverse), `None` when
    /// it is neither (the same plan) or unknown (a value no plan matches,
    /// or no `plans:` section).
    pub fn plan_move(&self, from: &str, to: &str) -> Option<bool> {
        let (a, pa) = self.resolve_plan(from)?;
        let (b, pb) = self.resolve_plan(to)?;
        if pa.paid != pb.paid {
            return Some(pb.paid);
        }
        match b.cmp(&a) {
            std::cmp::Ordering::Greater => Some(true),
            std::cmp::Ordering::Less => Some(false),
            std::cmp::Ordering::Equal => None,
        }
    }

    /// Whether the map can tell free users from paying ones: it declares
    /// at least one free plan and one paid plan (#713).
    pub fn knows_paid(&self) -> bool {
        self.plans.iter().any(|p| p.paid) && self.plans.iter().any(|p| !p.paid)
    }

    /// SQL expression over the raw `plan` column (#713): 1 for a paid
    /// plan, 0 for a free one, NULL for a value no plan matches or no
    /// plan; the first matching plan wins, as in [`FeatureMap::resolve_plan`].
    /// None unless [`FeatureMap::knows_paid`].
    pub fn plan_paid_sql(&self) -> Option<String> {
        if !self.knows_paid() {
            return None;
        }
        self.plan_paying_sql()
    }

    /// [`FeatureMap::plan_paid_sql`] for a map that declares at least one
    /// paid plan, with or without a free one (#714): the lifecycle's paid
    /// stage counts the people whose plan resolves to a paid plan. None
    /// when no plan is paid.
    pub fn plan_paying_sql(&self) -> Option<String> {
        if !self.plans.iter().any(|p| p.paid) {
            return None;
        }
        let mut s = String::from("CASE WHEN plan IS NULL THEN NULL");
        for p in &self.plans {
            let paid = u8::from(p.paid);
            for m in &p.matches {
                let pat = sql_escape(&m.trim().to_lowercase());
                if pat.contains('*') {
                    let like = pat
                        .replace('%', "\\%")
                        .replace('_', "\\_")
                        .replace('*', "%");
                    s.push_str(&format!(" WHEN lower(plan) LIKE '{like}' THEN {paid}"));
                } else {
                    s.push_str(&format!(" WHEN lower(plan) = '{pat}' THEN {paid}"));
                }
            }
        }
        s.push_str(" ELSE NULL END");
        Some(s)
    }

    /// Every feature whose routes match this path, in map order (the first
    /// one wins; more than one is an overlap, #240).
    pub fn features_for_path(&self, path: &str) -> Vec<&str> {
        self.features
            .iter()
            .filter(|f| f.entry.routes.iter().any(|r| route_matches(r, path)))
            .map(|f| f.key.as_str())
            .collect()
    }

    /// The feature a key belongs to now: itself, or the feature that lists
    /// it in `renamed_from`.
    pub fn current_key<'a>(&'a self, key: &'a str) -> Option<&'a str> {
        self.features.iter().find_map(|f| {
            (f.key == key || f.renamed_from.iter().any(|o| o == key)).then_some(f.key.as_str())
        })
    }

    /// The app outcomes feature `key` serves (a former key counts), in map
    /// order (#1077, D-171).
    pub fn outcomes_of(&self, key: &str) -> Vec<&Outcome> {
        let Some(f) = self
            .current_key(key)
            .and_then(|k| self.features.iter().find(|f| f.key == k))
        else {
            return Vec::new();
        };
        self.outcomes
            .iter()
            .filter(|o| f.serves.contains(&o.key))
            .collect()
    }

    /// The app outcomes `kpi` measures, in map order (#1077, D-171).
    pub fn outcomes_measured_by(&self, kpi: &str) -> Vec<&Outcome> {
        self.outcomes.iter().filter(|o| o.measure == kpi).collect()
    }

    /// Feature whose route matches this path.
    pub fn feature_for_path(&self, path: &str) -> Option<&str> {
        self.features
            .iter()
            .find(|f| f.entry.routes.iter().any(|r| route_matches(r, path)))
            .map(|f| f.key.as_str())
    }

    /// Churn window in days.
    pub fn churn_days(&self) -> u32 {
        self.churn_after_days.unwrap_or(DEFAULT_CHURN_DAYS)
    }

    /// SQL expression mapping the raw `role` column to the canonical role:
    /// `unmatched:<raw>` for values no rule covers, NULL when unidentified.
    pub fn role_sql(&self) -> String {
        if self.roles.is_empty() {
            return "role".into();
        }
        let mut s = String::from("CASE WHEN role IS NULL THEN NULL");
        for r in &self.roles {
            for m in &r.matches {
                let pat = sql_escape(&m.trim().to_lowercase());
                if pat.contains('*') {
                    let like = pat
                        .replace('%', "\\%")
                        .replace('_', "\\_")
                        .replace('*', "%");
                    s.push_str(&format!(
                        " WHEN lower(role) LIKE '{like}' THEN '{}'",
                        sql_escape(&r.key)
                    ));
                } else {
                    s.push_str(&format!(
                        " WHEN lower(role) = '{pat}' THEN '{}'",
                        sql_escape(&r.key)
                    ));
                }
            }
        }
        s.push_str(" ELSE concat('unmatched:', role) END");
        s
    }

    /// SQL expression giving the feature of an event: its `feature` column,
    /// else the feature whose success event it is, else the first feature
    /// whose route matches `path`.
    pub fn feature_sql(&self) -> String {
        let mut s = String::from("CASE");
        for f in &self.features {
            if !f.renamed_from.is_empty() {
                let olds: Vec<String> = f
                    .renamed_from
                    .iter()
                    .map(|o| format!("'{}'", sql_escape(o)))
                    .collect();
                s.push_str(&format!(
                    " WHEN feature IN ({}) THEN '{}'",
                    olds.join(", "),
                    sql_escape(&f.key)
                ));
            }
        }
        s.push_str(" WHEN feature IS NOT NULL THEN feature");
        for f in &self.features {
            if let Some(ev) = &f.success {
                s.push_str(&format!(
                    " WHEN event = '{}' THEN '{}'",
                    sql_escape(ev),
                    sql_escape(&f.key)
                ));
            }
        }
        for f in &self.features {
            for r in &f.entry.routes {
                s.push_str(&format!(
                    " WHEN regexp_like(path, '{}') THEN '{}'",
                    sql_escape(&route_regex(r)),
                    sql_escape(&f.key)
                ));
            }
        }
        s.push_str(" ELSE NULL END");
        s
    }
}

/// The value inside a SQL literal: quotes doubled by `openlens_sqlgen`,
/// the one place that does it (#310). `validate` refuses what `checked`
/// would.
fn sql_escape(s: &str) -> String {
    let q = openlens_sqlgen::quote(s);
    q[1..q.len() - 1].to_owned()
}

/// Turn a route pattern into an anchored regex: `:param` matches one
/// segment, `*` matches the rest.
pub fn route_regex(route: &str) -> String {
    let mut out = String::from("^");
    for (i, seg) in route.trim_end_matches('/').split('/').enumerate() {
        if i > 0 {
            out.push('/');
        }
        if seg == "*" {
            out.push_str(".*");
        } else if seg.starts_with(':') {
            out.push_str("[^/]+");
        } else {
            for c in seg.chars() {
                if c.is_ascii_alphanumeric() || c == '-' || c == '_' || c == '~' {
                    out.push(c);
                } else {
                    out.push('\\');
                    out.push(c);
                }
            }
        }
    }
    if out == "^" {
        out.push('/');
    }
    out.push_str("/?$");
    out
}

fn route_matches(route: &str, path: &str) -> bool {
    let r: Vec<&str> = route.trim_end_matches('/').split('/').collect();
    let p: Vec<&str> = path.trim_end_matches('/').split('/').collect();
    for (i, seg) in r.iter().enumerate() {
        if *seg == "*" {
            return true;
        }
        match p.get(i) {
            Some(ps) if seg.starts_with(':') && !ps.is_empty() => {}
            Some(ps) if ps == seg => {}
            _ => return false,
        }
    }
    r.len() == p.len()
}
