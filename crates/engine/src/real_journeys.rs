//! The journeys people really take to reach value, as a spec for
//! end-to-end tests (#1093, D-248). For each success event of the map:
//! the most frequent paths into it, each a list of pages with what people
//! clicked on them, how often it is taken and how often it succeeds.
//!
//! The spec goes into the app's repository, so nothing in it may come
//! from one person: a page's address keeps only the words the feature map
//! declares, a click only the name its authors gave it, and a path or a
//! click is told only when [`MIN_PEOPLE`] people made it.

use std::collections::{BTreeMap, HashMap, HashSet};

use openlens_featuremap::FeatureMap;
use openlens_query::QueryEngine;
use serde::Serialize;
use serde_json::Value;

use crate::{Filters, Result, int, lit, source, text};

/// The version of the spec's format.
pub const VERSION: u32 = 1;
/// The window read. The app's own rhythm (#1098) will give it.
pub const DAYS: i64 = 30;
/// The share of the successful sessions the paths of an event aim to
/// cover. What they do cover is in [`Success::covered`].
pub const COVER: f64 = 0.8;
/// Paths per success event, at most.
pub const MAX_PATHS: usize = 10;
/// Pages of a path, at most: the last ones before the success.
pub const MAX_PAGES: usize = 5;
/// Clicks told per page, at most.
pub const MAX_CLICKS: usize = 3;
/// People behind anything told.
pub const MIN_PEOPLE: usize = 3;
/// Success events read, at most.
pub const MAX_SUCCESSES: usize = 20;
/// Sessions read, the most recent first.
pub const MAX_SESSIONS: usize = 5_000;
/// Moments read of a session, the first ones.
const MAX_MOMENTS: usize = 300;
/// Parts kept of a page's address.
const MAX_PARTS: usize = 10;

/// What people clicked on a page. One of the two names is set.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct Click {
    /// The element's own `data-feature`.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub feature: Option<String>,
    /// Else its author's label (`aria-label` or `title`).
    #[serde(skip_serializing_if = "Option::is_none")]
    pub label: Option<String>,
    /// Sessions of the path that made it.
    pub sessions: usize,
}

/// A page of a path.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct Step {
    /// The page's address, with `:id` for each part the map does not
    /// declare.
    pub page: String,
    /// The feature the map gives the page.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub feature: Option<String>,
    /// The most frequent clicks, in the order people make them.
    pub clicks: Vec<Click>,
    /// Sessions that also clicked something without a `data-feature` or a
    /// label: a step the spec cannot name.
    pub unnamed_clicks: usize,
}

/// A path into a success event.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct Path {
    /// Stable while the success and the pages stay the same.
    pub id: String,
    /// Sessions that reached the success this way.
    pub sessions: usize,
    /// Their share of the event's successful sessions.
    pub share: f64,
    /// Sessions that went through these pages, successful or not.
    pub followed: usize,
    /// Of which reached the success from there on.
    pub succeeded: usize,
    /// `succeeded` over `followed`.
    pub success_rate: f64,
    /// Its 95% interval.
    pub interval: Option<(f64, f64)>,
    /// The pages, in order. The success follows the last one.
    pub steps: Vec<Step>,
}

/// A success event and the paths into it.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct Success {
    /// The event.
    pub event: String,
    /// The features it is the success of.
    pub features: Vec<String>,
    /// Sessions that reached it.
    pub sessions: usize,
    /// Successes sent without a session, such as from a server: no path
    /// can be read for them.
    pub without_session: i64,
    /// The share of `sessions` the paths cover.
    pub covered: f64,
    /// The most frequent paths, first the most taken.
    pub paths: Vec<Path>,
}

/// The spec.
#[derive(Debug, Clone, Serialize)]
pub struct Export {
    /// The format's version, [`VERSION`].
    pub version: u32,
    /// The project.
    pub project: String,
    /// The environment read.
    pub environment: String,
    /// The days read.
    pub days: i64,
    /// Sessions read.
    pub sessions: usize,
    /// Only the most recent [`MAX_SESSIONS`] sessions were read.
    pub sampled: bool,
    /// The share of successful sessions aimed at, [`COVER`].
    pub cover: f64,
    /// Every success event of the map.
    pub successes: Vec<Success>,
    /// What to know when reading it.
    pub notes: Vec<String>,
}

/// A page as told: its masked address and its feature.
type Page = (String, Option<String>);
/// A click's name: its feature, or its label.
#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord)]
enum Name {
    Feature(String),
    Label(String),
}

/// A page of a session, and the clicks on it.
#[derive(Debug, Default)]
struct Visit {
    page: usize,
    clicks: Vec<Option<Name>>,
}

/// The first time a session reached a success.
#[derive(Debug, Clone, Copy)]
struct Win {
    /// Index of its visit.
    visit: usize,
    /// Clicks made on that visit before it.
    clicks: usize,
}

#[derive(Debug, Default)]
struct Session {
    person: String,
    visits: Vec<Visit>,
    wins: BTreeMap<String, Option<Win>>,
}

/// The words of the map's routes: the only parts of an address told.
fn words(map: &FeatureMap) -> HashSet<&str> {
    map.features
        .iter()
        .flat_map(|f| f.entry.routes.iter())
        .flat_map(|r| r.split('/'))
        .filter(|s| !s.is_empty() && *s != "*" && !s.starts_with(':'))
        .collect()
}

/// `path` with `:id` for each part that is not one of `words`.
fn masked(path: &str, words: &HashSet<&str>) -> String {
    let path = path.split(['?', '#']).next().unwrap_or_default();
    let parts: Vec<&str> = path
        .split('/')
        .filter(|s| !s.is_empty())
        .take(MAX_PARTS)
        .map(|s| if words.contains(s) { s } else { ":id" })
        .collect();
    format!("/{}", parts.join("/"))
}

/// A name an author gave, or `None` when it reads as something else: an
/// address, a long number, or characters that do not belong in a name.
fn clean(name: &str) -> Option<String> {
    let name = name.trim();
    let mut digits = 0;
    for c in name.chars() {
        digits = if c.is_ascii_digit() { digits + 1 } else { 0 };
        if digits > 6 || c == '@' || c == '\\' || c.is_control() {
            return None;
        }
    }
    (!name.is_empty() && name.chars().count() <= 60).then(|| name.to_owned())
}

/// The sessions read, folded, with their pages numbered.
#[derive(Debug, Default)]
struct Read {
    pages: Vec<Page>,
    numbers: HashMap<Page, usize>,
    sessions: Vec<Session>,
}

impl Read {
    fn number(&mut self, page: Page) -> usize {
        if let Some(n) = self.numbers.get(&page) {
            return *n;
        }
        let n = self.pages.len();
        self.pages.push(page.clone());
        self.numbers.insert(page, n);
        n
    }

    /// Add a session: its moments in order, each `kind`, path, feature and
    /// name, separated by tabs. The kinds are `p` (a page view), `f` and
    /// `l` (a click named by its feature or its label) and `s` (a success,
    /// named by its event).
    fn add(&mut self, person: String, moments: &[&str], words: &HashSet<&str>) {
        let mut s = Session {
            person,
            ..Session::default()
        };
        for m in moments {
            let mut parts = m.splitn(4, '\t');
            let mut next = || parts.next().unwrap_or_default();
            let (kind, path, feature, name) = (next(), next(), next(), next());
            // A click or a success before any page view, as in a session
            // that resumes, is on the page it names.
            if !path.is_empty() && (kind == "p" || s.visits.is_empty()) {
                let feature = (!feature.is_empty()).then(|| feature.to_owned());
                let page = self.number((masked(path, words), feature));
                if s.visits.last().is_none_or(|v| v.page != page) {
                    s.visits.push(Visit {
                        page,
                        clicks: Vec::new(),
                    });
                }
            }
            match kind {
                "f" | "l" => {
                    if let Some(v) = s.visits.last_mut() {
                        v.clicks.push(clean(name).map(|n| {
                            if kind == "f" {
                                Name::Feature(n)
                            } else {
                                Name::Label(n)
                            }
                        }));
                    }
                }
                "s" => {
                    let win = s.visits.last().map(|v| Win {
                        visit: s.visits.len() - 1,
                        clicks: v.clicks.len(),
                    });
                    s.wins.entry(name.to_owned()).or_insert(win);
                }
                _ => {}
            }
        }
        self.sessions.push(s);
    }

    /// The paths into `event`, and the share of its sessions they cover.
    /// They have the same number of pages: as many as possible, as long as
    /// the paths cover [`COVER`], else the number that covers the most.
    fn paths(&self, event: &str) -> (usize, f64, Vec<Path>) {
        let won: Vec<(&Session, Option<Win>)> = self
            .sessions
            .iter()
            .filter_map(|s| s.wins.get(event).map(|w| (s, *w)))
            .collect();
        if won.is_empty() {
            return (0, 0.0, Vec::new());
        }
        let mut best: (usize, Vec<Group<'_>>) = (0, Vec::new());
        for depth in (1..=MAX_PAGES).rev() {
            let groups = grouped(&won, depth);
            let covered: usize = groups.iter().map(|g| g.sessions.len()).sum();
            if covered > best.0 {
                best = (covered, groups);
            }
            if best.0 as f64 >= COVER * won.len() as f64 {
                break;
            }
        }
        let paths = best
            .1
            .iter()
            .map(|g| self.path(event, g, won.len()))
            .collect();
        (won.len(), best.0 as f64 / won.len() as f64, paths)
    }

    fn path(&self, event: &str, g: &Group<'_>, won: usize) -> Path {
        let (mut followed, mut succeeded) = (0, 0);
        for s in &self.sessions {
            let Some(end) = s.follows(&g.pages) else {
                continue;
            };
            // A success before these pages, or on no page, says nothing
            // about them: that session is left out.
            let after = s.wins.get(event).map(|w| w.is_some_and(|w| w.visit >= end));
            if after != Some(false) {
                followed += 1;
            }
            if after == Some(true) {
                succeeded += 1;
            }
        }
        let steps: Vec<Step> = g
            .pages
            .iter()
            .enumerate()
            .map(|(i, p)| self.step(*p, i, g))
            .collect();
        let pages: Vec<&str> = steps.iter().map(|s| s.page.as_str()).collect();
        let share = |k: usize, n: usize| if n == 0 { 0.0 } else { k as f64 / n as f64 };
        Path {
            id: crate::commands::short_hash(&format!("{event}\n{}", pages.join("\n"))),
            sessions: g.sessions.len(),
            share: share(g.sessions.len(), won),
            followed,
            succeeded,
            success_rate: share(succeeded, followed),
            interval: crate::stats::wilson(succeeded as i64, followed as i64),
            steps,
        }
    }

    /// Page `i` of the path of `g`, with what its sessions clicked there.
    fn step(&self, page: usize, i: usize, g: &Group<'_>) -> Step {
        // Per name: its sessions, its people, and the sum of its ranks.
        let mut names: BTreeMap<&Name, (usize, HashSet<&str>, usize)> = BTreeMap::new();
        let mut unnamed = 0;
        for (s, w) in &g.sessions {
            let at = w.visit + 1 + i - g.pages.len();
            let Some(v) = s.visits.get(at) else {
                continue;
            };
            let until = if at == w.visit {
                w.clicks
            } else {
                v.clicks.len()
            };
            let clicks: Vec<&Option<Name>> = v.clicks.iter().take(until).collect();
            if clicks.iter().any(|c| c.is_none()) {
                unnamed += 1;
            }
            let mut seen: Vec<&Name> = Vec::new();
            for n in clicks.into_iter().flatten() {
                if !seen.contains(&n) {
                    let e = names.entry(n).or_default();
                    e.0 += 1;
                    e.1.insert(&s.person);
                    e.2 += seen.len();
                    seen.push(n);
                }
            }
        }
        let mut top: Vec<(&Name, usize, f64)> = names
            .into_iter()
            .filter(|(_, (_, people, _))| people.len() >= MIN_PEOPLE)
            .map(|(n, (sessions, _, ranks))| (n, sessions, ranks as f64 / sessions as f64))
            .collect();
        // Both sorts are stable: equals stay in the order of their names.
        top.sort_by_key(|(_, sessions, _)| std::cmp::Reverse(*sessions));
        top.truncate(MAX_CLICKS);
        top.sort_by(|a, b| a.2.total_cmp(&b.2));
        let (page, feature) = self.pages.get(page).cloned().unwrap_or_default();
        Step {
            page,
            feature,
            clicks: top
                .into_iter()
                .map(|(n, sessions, _)| {
                    let (feature, label) = match n {
                        Name::Feature(f) => (Some(f.clone()), None),
                        Name::Label(l) => (None, Some(l.clone())),
                    };
                    Click {
                        feature,
                        label,
                        sessions,
                    }
                })
                .collect(),
            unnamed_clicks: unnamed,
        }
    }
}

impl Session {
    /// The visit that ends the first run of `pages` in this session.
    fn follows(&self, pages: &[usize]) -> Option<usize> {
        self.visits
            .windows(pages.len().max(1))
            .position(|w| w.iter().map(|v| v.page).eq(pages.iter().copied()))
            .map(|i| i + pages.len().saturating_sub(1))
    }
}

/// Sessions that reached a success through the same pages.
#[derive(Debug)]
struct Group<'a> {
    pages: Vec<usize>,
    sessions: Vec<(&'a Session, Win)>,
}

/// The sessions of `won` by their last `depth` pages before the success:
/// the [`MAX_PATHS`] largest groups, each of [`MIN_PEOPLE`] people at
/// least.
fn grouped<'a>(won: &[(&'a Session, Option<Win>)], depth: usize) -> Vec<Group<'a>> {
    let mut by: BTreeMap<Vec<usize>, Vec<(&'a Session, Win)>> = BTreeMap::new();
    for (s, w) in won {
        let Some(w) = w else { continue };
        let end = w.visit + 1;
        let pages: Vec<usize> = s
            .visits
            .iter()
            .take(end)
            .skip(end.saturating_sub(depth))
            .map(|v| v.page)
            .collect();
        by.entry(pages).or_default().push((*s, *w));
    }
    let mut groups: Vec<Group<'a>> = by
        .into_iter()
        .filter(|(_, sessions)| {
            let people: HashSet<&str> = sessions.iter().map(|(s, _)| s.person.as_str()).collect();
            people.len() >= MIN_PEOPLE
        })
        .map(|(pages, sessions)| Group { pages, sessions })
        .collect();
    groups.sort_by_key(|g| std::cmp::Reverse(g.sessions.len()));
    groups.truncate(MAX_PATHS);
    groups
}

/// The success events of `map` in its order, each with its features.
fn successes(map: &FeatureMap) -> Vec<(String, Vec<String>)> {
    let mut out: Vec<(String, Vec<String>)> = Vec::new();
    for f in &map.features {
        let Some(event) = &f.success else { continue };
        match out.iter_mut().find(|(e, _)| e == event) {
            Some((_, keys)) => keys.push(f.key.clone()),
            None => out.push((event.clone(), vec![f.key.clone()])),
        }
    }
    out
}

/// The spec of `project`: at most [`MAX_SESSIONS`] sessions of the last
/// [`DAYS`] days, in one environment, the team left out.
pub async fn export(
    q: &QueryEngine,
    project: &str,
    map: Option<&FeatureMap>,
    f: &Filters,
) -> Result<Export> {
    let mut out = Export {
        version: VERSION,
        project: project.to_owned(),
        environment: f.environment.clone(),
        days: DAYS,
        sessions: 0,
        sampled: false,
        cover: COVER,
        successes: Vec::new(),
        notes: Vec::new(),
    };
    let mut events = map.map(successes).unwrap_or_default();
    let Some(map) = map.filter(|_| !events.is_empty()) else {
        out.notes.push(
            "The feature map declares no success event, so there is no journey to read.".to_owned(),
        );
        return Ok(out);
    };
    if events.len() > MAX_SUCCESSES {
        out.notes.push(format!(
            "Only the first {MAX_SUCCESSES} of the map's {} success events were read.",
            events.len()
        ));
        events.truncate(MAX_SUCCESSES);
    }
    let q = &q.with_params(&f.params()?);
    let src = source(Some(map));
    let own = crate::own_feature(&src);
    let label = crate::pages::AUTHOR_LABEL;
    let w = f.clause(DAYS)?;
    let names = events
        .iter()
        .map(|(e, _)| lit(e))
        .collect::<Result<Vec<_>>>()?
        .join(", ");
    // A moment is one text, its parts separated by tabs.
    let sql = format!(
        "WITH moments AS (SELECT session_id, distinct_id, timestamp, uuid, event, path, feature, \
             {own} AS own, CASE WHEN event = '$click' THEN {label} END AS label \
           FROM {src} WHERE {w} AND session_id IS NOT NULL \
             AND event IN ('$pageview', '$click', {names})), \
         recent AS (SELECT session_id, max(timestamp) AS last FROM moments GROUP BY session_id \
           ORDER BY last DESC, session_id LIMIT {MAX_SESSIONS}), \
         ranked AS (SELECT *, row_number() OVER (PARTITION BY session_id ORDER BY timestamp, uuid) AS rn \
           FROM moments WHERE session_id IN (SELECT session_id FROM recent)) \
         SELECT session_id, min(distinct_id) AS person, array_agg(concat( \
             CASE WHEN event = '$pageview' THEN 'p' WHEN event <> '$click' THEN 's' \
                  WHEN own IS NOT NULL THEN 'f' ELSE 'l' END, '\t', \
             replace(coalesce(CAST(path AS VARCHAR), ''), '\t', ' '), '\t', \
             replace(coalesce(CAST(feature AS VARCHAR), ''), '\t', ' '), '\t', \
             CASE WHEN event = '$pageview' THEN '' WHEN event <> '$click' THEN CAST(event AS VARCHAR) \
                  ELSE coalesce(CAST(own AS VARCHAR), label, '') END) ORDER BY rn) AS moments \
         FROM ranked WHERE rn <= {MAX_MOMENTS} GROUP BY session_id ORDER BY session_id"
    );
    let words = words(map);
    let mut read = Read::default();
    for r in &q.sql(project, &sql).await?.rows {
        let moments: Vec<&str> = r
            .get("moments")
            .and_then(Value::as_array)
            .map(|a| a.iter().filter_map(Value::as_str).collect())
            .unwrap_or_default();
        read.add(text(r, "person").unwrap_or_default(), &moments, &words);
    }
    let sql = format!(
        "SELECT event, count(*) AS n FROM {src} WHERE {w} AND session_id IS NULL \
         AND event IN ({names}) GROUP BY event"
    );
    let alone: HashMap<String, i64> = q
        .sql(project, &sql)
        .await?
        .rows
        .iter()
        .filter_map(|r| Some((text(r, "event")?, int(r, "n"))))
        .collect();
    out.sessions = read.sessions.len();
    out.sampled = out.sessions >= MAX_SESSIONS;
    out.successes = events
        .into_iter()
        .map(|(event, features)| {
            let (sessions, covered, paths) = read.paths(&event);
            Success {
                without_session: alone.get(&event).copied().unwrap_or(0),
                event,
                features,
                sessions,
                covered,
                paths,
            }
        })
        .collect();
    out.notes.extend(notes(&out));
    Ok(out)
}

/// What the numbers alone do not say.
fn notes(e: &Export) -> Vec<String> {
    let mut v = Vec::new();
    let steps = || {
        e.successes
            .iter()
            .flat_map(|s| s.paths.iter())
            .flat_map(|p| p.steps.iter())
    };
    if e.sampled {
        v.push(format!(
            "Only the {MAX_SESSIONS} most recent sessions were read."
        ));
    }
    if e.successes
        .iter()
        .any(|s| s.sessions > 0 && s.covered < COVER)
    {
        v.push(format!(
            "Some events are covered under {:.0}%: their other paths were each taken by fewer than {MIN_PEOPLE} people, or come after the first {MAX_PATHS}.",
            COVER * 100.0
        ));
    }
    if steps().any(|s| s.page.contains(":id")) {
        v.push(
            "`:id` stands for a part of an address the feature map does not declare. Add the page to a feature's `routes` to see its words."
                .to_owned(),
        );
    }
    if steps().any(|s| s.unnamed_clicks > 0) {
        v.push(
            "`unnamed_clicks` counts sessions that clicked something without a `data-feature`, an `aria-label` or a `title`. Name the element to see it here."
                .to_owned(),
        );
    }
    v
}

#[cfg(test)]
mod tests;
