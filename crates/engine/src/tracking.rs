//! The map as the tracking plan, measured (#1079, D-175): what arrives of
//! the events the map declares (`events:` per feature). Three map health
//! findings, each with its counts and a YAML fix:
//!
//! - `event_missing` (warning): a declared event that stopped arriving in
//!   the current release, judged from its own rate before it (at least
//!   [`MIN_EXPECTED`] were expected and none came), or that never arrived
//!   in 30 days of at least [`MIN_SESSIONS`] sessions. On a success event
//!   it replaces `success_never`;
//! - `prop_missing` (warning): more than [`MAX_MISSING_SHARE`] of at least
//!   [`MIN_OCCURRENCES`] occurrences of a declared event without one of its
//!   `required` properties (absent or null), in the current release, else
//!   the last 30 days;
//! - `event_undeclared` (info): the [`MAX_UNDECLARED`] most frequent custom
//!   events no feature declares (`events`, `success`, `steps` or the
//!   `churn_event`).
//!
//! Only a map with some `events:` list is read and judged: another runs
//! no extra query and scores as before. A solo audience gets no absence
//! finding (D-160), and a feature nobody used gets its `dead` finding, not
//! one per event. Declared events never count toward a feature's use:
//! attribution stays `data-feature`, the success event and the routes.

use std::collections::{BTreeMap, HashMap, HashSet};

use openlens_featuremap::{DeclaredEvent, FeatureMap};
use openlens_query::QueryEngine;
use serde::Serialize;

use crate::maphealth::Finding;
use crate::{Filters, Result, int, source, text};

/// Sessions in 30 days from which a declared event that never arrived is
/// missing.
pub const MIN_SESSIONS: i64 = 20;
/// Occurrences expected in the current release, from the event's rate
/// before it, from which none arriving is missing.
pub const MIN_EXPECTED: f64 = 5.0;
/// Occurrences of an event from which its required properties are judged.
pub const MIN_OCCURRENCES: i64 = 20;
/// The share of an event's occurrences without a required property above
/// which the property is missing.
pub const MAX_MISSING_SHARE: f64 = 0.1;
/// Undeclared custom events reported, the most frequent first.
pub const MAX_UNDECLARED: usize = 10;
/// Custom event names read to find the undeclared ones.
const MAX_CUSTOM: usize = 1000;

/// How often one declared event arrived.
#[derive(Debug, Clone, Default)]
pub struct Counts {
    /// In the last 30 days.
    pub all: i64,
    /// In the current release.
    pub release: i64,
    /// In the 30 days, before the current release's first event.
    pub before: i64,
    /// When the last one arrived (UTC).
    pub last: Option<String>,
    /// Per required property of the map, the occurrences without it in the
    /// period judged: the current release, else the 30 days.
    pub without: BTreeMap<String, i64>,
}

/// Sessions in the windows the counts are read on.
#[derive(Debug, Clone, Copy, Default)]
pub struct Sessions {
    /// In the last 30 days.
    pub all: i64,
    /// In the current release.
    pub release: i64,
    /// In the 30 days, before the current release's first event.
    pub before: i64,
}

/// What arrived of the declared events.
#[derive(Debug, Clone, Default)]
pub struct Observed {
    /// The current release and its first event (epoch seconds), when the
    /// environment has one: the release drift reads (D-070).
    pub release: Option<(String, i64)>,
    /// Sessions in each window.
    pub sessions: Sessions,
    /// Per declared event name.
    pub events: HashMap<String, Counts>,
    /// Custom events no feature declares, the most frequent first: (name,
    /// events in 30 days, the feature most of them count for).
    pub undeclared: Vec<(String, i64, Option<String>)>,
}

impl Observed {
    /// The occurrences of `c` in the period judged.
    fn judged(&self, c: &Counts) -> i64 {
        if self.release.is_some() {
            c.release
        } else {
            c.all
        }
    }

    /// The period judged, in words.
    fn period(&self) -> String {
        match &self.release {
            Some((r, _)) => format!("in release `{r}`"),
            None => "in 30 days".to_owned(),
        }
    }
}

/// One declared event as `map_health` and the Events page show it.
#[derive(Debug, Clone, Default, PartialEq, Serialize)]
pub struct Declared {
    /// Its name.
    pub name: String,
    /// The feature that declares it.
    pub feature: String,
    /// Its properties, the required ones included.
    pub props: Vec<String>,
    /// Of them, the required ones.
    pub required: Vec<String>,
    /// Events in the last 30 days.
    pub events: i64,
    /// When the last one arrived (UTC), if any did in 30 days.
    pub last_seen: Option<String>,
}

/// The declared events of `m`, in map order, with what arrived.
#[must_use]
pub fn declared(m: &FeatureMap, o: &Observed) -> Vec<Declared> {
    m.declared_events()
        .map(|(key, e)| {
            let c = o.events.get(&e.name);
            Declared {
                name: e.name.clone(),
                feature: key.to_owned(),
                props: e.all_props().into_iter().map(str::to_owned).collect(),
                required: e.required.clone(),
                events: c.map_or(0, |c| c.all),
                last_seen: c.and_then(|c| c.last.clone()),
            }
        })
        .collect()
}

/// The declared events of `m` over the last 30 days of `f`, for the
/// Events page; none when the map declares none, or when they could not
/// be read (the page then shows no card).
pub async fn declared_events(
    q: &QueryEngine,
    project: &str,
    m: Option<&FeatureMap>,
    f: &Filters,
) -> Vec<Declared> {
    let Some(m) = m.filter(|m| m.has_tracking_plan()) else {
        return Vec::new();
    };
    let Ok(params) = f.params() else {
        return Vec::new();
    };
    let q = &q.with_params(&params);
    match counts(q, project, m, f, None).await {
        Ok(events) => declared(
            m,
            &Observed {
                events,
                ..Observed::default()
            },
        ),
        Err(_) => Vec::new(),
    }
}

/// The SQL conditions of an event in `release` (since its first event)
/// and before it; never true without a release.
fn windows(release: Option<&(String, i64)>) -> Result<(String, String)> {
    Ok(match release {
        Some((r, t)) => (
            format!("release = {}", crate::lit(r)?),
            format!("date_part('epoch', timestamp) < {t}"),
        ),
        None => ("FALSE".to_owned(), "FALSE".to_owned()),
    })
}

/// Per declared event of `m`, how often it arrived in the last 30 days, in
/// `release` and before it, and without each required property in the
/// period judged: one query.
async fn counts(
    q: &QueryEngine,
    project: &str,
    m: &FeatureMap,
    f: &Filters,
    release: Option<&(String, i64)>,
) -> Result<HashMap<String, Counts>> {
    let names: Vec<String> = m
        .declared_events()
        .filter_map(|(_, e)| crate::lit(&e.name).ok())
        .collect();
    let mut out = HashMap::new();
    if names.is_empty() {
        return Ok(out);
    }
    let w30 = f.clause(30)?;
    let (in_release, before) = windows(release)?;
    let judged = if release.is_some() {
        in_release.clone()
    } else {
        "TRUE".to_owned()
    };
    let mut required: Vec<&str> = m
        .declared_events()
        .flat_map(|(_, e)| e.required.iter().map(String::as_str))
        .collect();
    required.sort_unstable();
    required.dedup();
    let mut cols = String::new();
    for (i, p) in required.iter().enumerate() {
        // A property name the map takes is written as is in the stored
        // JSON (`valid_prop`): absent, or null, it is missing.
        let key = crate::lit(&format!("\"{p}\":"))?;
        let null = crate::lit(&format!("\"{p}\":null"))?;
        cols.push_str(&format!(
            ", sum(CASE WHEN ({judged}) AND (coalesce(strpos(properties, {key}), 0) = 0 \
             OR coalesce(strpos(properties, {null}), 0) > 0) THEN 1 ELSE 0 END) AS m{i}"
        ));
    }
    let sql = format!(
        "SELECT event, count(*) AS n, \
         sum(CASE WHEN {in_release} THEN 1 ELSE 0 END) AS n_release, \
         sum(CASE WHEN {before} THEN 1 ELSE 0 END) AS n_before, \
         CAST(max(timestamp) AS VARCHAR) AS last_at{cols} \
         FROM events WHERE {w30} AND event IN ({}) GROUP BY event",
        names.join(", ")
    );
    for r in &q.sql(project, &sql).await?.rows {
        let Some(name) = text(r, "event") else {
            continue;
        };
        let without = required
            .iter()
            .enumerate()
            .map(|(i, p)| ((*p).to_owned(), int(r, &format!("m{i}"))))
            .collect();
        out.insert(
            name,
            Counts {
                all: int(r, "n"),
                release: int(r, "n_release"),
                before: int(r, "n_before"),
                last: text(r, "last_at"),
                without,
            },
        );
    }
    Ok(out)
}

/// Read what arrived of `m`'s declared events, the sessions they are
/// judged against and the custom events no feature declares; nothing is
/// read when the map declares no event. `release` is the current release
/// and its first event, as drift found it; `q` is bound to `f`'s values.
pub(crate) async fn load(
    q: &QueryEngine,
    project: &str,
    m: &FeatureMap,
    f: &Filters,
    release: Option<(String, i64)>,
) -> Result<Observed> {
    let mut o = Observed {
        release: release.filter(|(r, _)| crate::lit(r).is_ok()),
        ..Observed::default()
    };
    if !m.has_tracking_plan() {
        return Ok(o);
    }
    let w30 = f.clause(30)?;
    let (in_release, before) = windows(o.release.as_ref())?;
    let sessions = format!(
        "SELECT count(DISTINCT session_id) AS s, \
         count(DISTINCT CASE WHEN {in_release} THEN session_id END) AS s_release, \
         count(DISTINCT CASE WHEN {before} THEN session_id END) AS s_before \
         FROM events WHERE {w30}"
    );
    let custom = format!(
        "SELECT event, count(*) AS n FROM events WHERE {w30} AND event NOT LIKE '$%' \
         GROUP BY event ORDER BY n DESC LIMIT {MAX_CUSTOM}"
    );
    let (c, s, u) = futures::join!(
        counts(q, project, m, f, o.release.as_ref()),
        q.sql(project, &sessions),
        q.sql(project, &custom)
    );
    o.events = c?;
    if let Some(r) = s?.rows.first() {
        o.sessions = Sessions {
            all: int(r, "s"),
            release: int(r, "s_release"),
            before: int(r, "s_before"),
        };
    }
    let known = m.known_events();
    let undeclared: Vec<(String, i64)> = u?
        .rows
        .iter()
        .filter_map(|r| Some((text(r, "event")?, int(r, "n"))))
        .filter(|(e, _)| !known.contains(e.as_str()))
        .take(MAX_UNDECLARED)
        .collect();
    if undeclared.is_empty() {
        return Ok(o);
    }
    // The feature most of each one counts for, to say where to declare it.
    let list: Vec<String> = undeclared
        .iter()
        .filter_map(|(e, _)| crate::lit(e).ok())
        .collect();
    let src = source(Some(m));
    let main = format!(
        "SELECT event, feature, count(*) AS n FROM {src} WHERE {w30} AND event IN ({}) \
         AND feature IS NOT NULL GROUP BY event, feature ORDER BY n DESC",
        list.join(", ")
    );
    let mut top: HashMap<String, String> = HashMap::new();
    if !list.is_empty() {
        for r in &q.sql(project, &main).await?.rows {
            if let (Some(e), Some(k)) = (text(r, "event"), text(r, "feature")) {
                top.entry(e).or_insert(k);
            }
        }
    }
    o.undeclared = undeclared
        .into_iter()
        .map(|(e, n)| {
            let k = top.get(&e).cloned();
            (e, n, k)
        })
        .collect();
    Ok(o)
}

/// The tracking plan's findings (pure), each with the event it is about:
/// `used` are the features someone used in the last 30 days, `solo` says
/// the audience is solo (no absence is judged then).
#[must_use]
pub fn findings(
    m: &FeatureMap,
    o: &Observed,
    used: &HashSet<&str>,
    solo: bool,
) -> Vec<(String, Finding)> {
    let mut out = Vec::new();
    if !m.has_tracking_plan() {
        return out;
    }
    let period = o.period();
    for (key, e) in m.declared_events() {
        let c = o.events.get(&e.name).cloned().unwrap_or_default();
        if !solo
            && used.contains(key)
            && let Some(f) = missing(key, e, &c, o)
        {
            out.push((e.name.clone(), f));
        }
        let judged = o.judged(&c);
        if judged < MIN_OCCURRENCES {
            continue;
        }
        for p in &e.required {
            let without = c.without.get(p).copied().unwrap_or(0);
            if without as f64 <= MAX_MISSING_SHARE * judged as f64 {
                continue;
            }
            let name = &e.name;
            out.push((
                name.clone(),
                Finding {
                    kind: "prop_missing",
                    level: "warning",
                    feature: Some(key.to_owned()),
                    message: format!(
                        "{} of `{name}` events arrive without `{p}`, which `{key}` declares required",
                        crate::shares::words(without as f64 / judged as f64)
                    ),
                    evidence: format!("{without} of {judged} events {period} without it or with it null"),
                    fix: Some(format!(
                        "# Send `{p}` with every `{name}`: openlens.track(\"{name}\", {{ {p}: … }})\n# or, if it is optional, move it from `required` to `props`:\n- key: {key}\n  events:\n    - name: {name}\n      props: [{p}]"
                    )),
                    impact: without,
                },
            ));
        }
    }
    for (name, n, feature) in &o.undeclared {
        out.push((
            name.clone(),
            Finding {
                kind: "event_undeclared",
                level: "info",
                feature: feature.clone(),
                message: format!("the app sends `{name}` but no feature declares it"),
                evidence: match feature {
                    Some(k) => format!("{n} events in 30 days, most of them on `{k}`"),
                    None => format!("{n} events in 30 days"),
                },
                fix: Some(format!(
                    "# Declare it on the feature that sends it:\n- key: {}\n  events:\n    - name: {name}",
                    feature.as_deref().unwrap_or("<feature>")
                )),
                impact: *n,
            },
        ));
    }
    out
}

/// Whether the declared event `e` of `key` is missing, and why.
fn missing(key: &str, e: &DeclaredEvent, c: &Counts, o: &Observed) -> Option<Finding> {
    let name = &e.name;
    let (message, evidence, impact) = if c.all == 0 {
        if o.sessions.all < MIN_SESSIONS {
            return None;
        }
        (
            format!("`{name}`, declared by `{key}`, never arrived in 30 days"),
            format!("0 events in {} sessions over 30 days", o.sessions.all),
            o.sessions.all,
        )
    } else {
        let (release, _) = o.release.as_ref()?;
        if c.release > 0 || c.before == 0 || o.sessions.before == 0 {
            return None;
        }
        let expected = c.before as f64 * o.sessions.release as f64 / o.sessions.before as f64;
        if expected < MIN_EXPECTED {
            return None;
        }
        (
            format!("`{name}`, declared by `{key}`, stopped arriving in release `{release}`"),
            format!(
                "{} events in the {} sessions before `{release}`, none in its {} sessions, where about {expected:.0} were expected",
                c.before, o.sessions.before, o.sessions.release
            ),
            c.before,
        )
    };
    // An undeclared event on the same feature: probably its new name.
    let renamed = o
        .undeclared
        .iter()
        .find(|(_, _, k)| k.as_deref() == Some(key))
        .map(|(n, _, _)| n.as_str());
    let fix = match renamed {
        Some(new) => format!(
            "# `{new}` arrives on `{key}` and no feature declares it: if `{name}` was renamed, declare the new name:\n- key: {key}\n  events:\n    - name: {new}   # was {name}\n# else send it again: openlens.track(\"{name}\")"
        ),
        None => format!(
            "# Send it where it happens: openlens.track(\"{name}\")\n# or, if the app no longer sends it, drop it from `{key}`'s events:\n- key: {key}\n  events: []   # without {name}"
        ),
    };
    Some(Finding {
        kind: "event_missing",
        level: "warning",
        feature: Some(key.to_owned()),
        message,
        evidence,
        fix: Some(fix),
        impact,
    })
}

#[cfg(test)]
mod tests;
