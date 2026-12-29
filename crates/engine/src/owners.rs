//! News to the owners of features (#1113, D-206), without a new setting
//! or a new recipient.
//!
//! - **The weekly digest** goes to the recipients it had. The copy of one
//!   who owns features opens with *Your features* ([`news`], [`copies`]).
//! - **An alert about a feature** names its owner's display name
//!   ([`line`]), never their email; its recipients do not change.
//!
//! The map is written by agents, so it never decides who receives a
//! message: an owner who is not a recipient is only named.

use std::collections::BTreeMap;

use openlens_featuremap::{Feature, FeatureMap};
use openlens_meta::User;

use crate::app_text::inert;
use crate::commands::Host;
use crate::digest::{Digest, task_trend};
use crate::handbook::{display, member, one_line, read_health};

/// Features told per recipient and project; the rest are counted.
pub const MAX_OWNED: usize = 10;
/// The longest feature name in a message, in characters.
const MAX_NAME: usize = 120;

/// The address of a recipient, lower case: `Ana <a@b.c>` gives `a@b.c`.
fn address(to: &str) -> String {
    let inside = to
        .rsplit_once('<')
        .and_then(|(_, a)| a.split_once('>'))
        .map_or(to, |(a, _)| a);
    inside.trim().to_lowercase()
}

/// Whether `u` is one of the recipients `to`.
#[must_use]
pub fn receives(u: &User, to: &[String]) -> bool {
    to.iter().any(|t| address(t) == u.email)
}

/// The team member who owns `f`, when its `owner` names one who can see
/// `project`.
fn owner<'a>(f: &Feature, users: &'a [User], project: &str) -> Option<&'a User> {
    let written = f.owner.as_deref().filter(|o| !o.trim().is_empty())?;
    member(written, users, project).ok()
}

/// One owned feature, as the digest tells it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct OwnedFeature {
    /// Its key.
    pub key: String,
    /// Its name.
    pub name: String,
    /// How it does, in one sentence; none when it could not be read.
    pub health: Option<String>,
    /// What its week was, in short sentences.
    pub week: Vec<String>,
    /// Its page.
    pub url: String,
}

/// What a recipient owns in one project.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Yours {
    /// Their features, in the map's order, at most [`MAX_OWNED`].
    pub features: Vec<OwnedFeature>,
    /// How many more they own.
    pub more: usize,
}

/// What changed this week for `f`, from the digest `d`.
fn week(f: &Feature, d: &Digest) -> Vec<String> {
    let mut out = Vec::new();
    if let Some((k, t)) = d.tasks.iter().find(|(k, _)| *k == f.key) {
        out.push(format!(
            "Completed tasks this week: {} {}.",
            t.now,
            task_trend(d, k, t)
        ));
    }
    for b in d.below_target.iter().filter(|b| b.feature == f.key) {
        // It can name a page, which is data from the app.
        out.push(format!("Below target: {}.", inert(&b.words())));
    }
    out
}

/// Per recipient of `to` who owns features of `project`, those features:
/// how each does, as the feature's page says it, and their week in `d`.
/// Reads nothing when nobody does.
pub async fn news<H: Host>(
    host: &H,
    project: &str,
    to: &[String],
    d: &Digest,
    base: &str,
) -> BTreeMap<String, Yours> {
    let Some((map, version)) = host.feature_map(project).await else {
        return BTreeMap::new();
    };
    let users = host.meta().users().unwrap_or_default();
    let mut told: FeatureMap = map.clone();
    told.features.clear();
    let mut keys: BTreeMap<&String, (Vec<&Feature>, usize)> = BTreeMap::new();
    for t in to {
        let one = std::slice::from_ref(t);
        let mut mine: Vec<&Feature> = map
            .features
            .iter()
            .filter(|f| owner(f, &users, project).is_some_and(|u| receives(u, one)))
            .collect();
        let more = mine.len().saturating_sub(MAX_OWNED);
        mine.truncate(MAX_OWNED);
        if mine.is_empty() {
            continue;
        }
        for f in &mine {
            if !told.features.iter().any(|x| x.key == f.key) {
                told.features.push((*f).clone());
            }
        }
        keys.insert(t, (mine, more));
    }
    if keys.is_empty() {
        return BTreeMap::new();
    }
    let production = crate::releases::PRODUCTION;
    let read = read_health(host, project, production, &told, version).await;
    keys.into_iter()
        .map(|(t, (mine, more))| {
            let features = mine
                .into_iter()
                .map(|f| OwnedFeature {
                    key: f.key.clone(),
                    name: one_line(&f.name, MAX_NAME),
                    health: read.features.get(&f.key).map(|h| h.summary.clone()),
                    week: week(f, d),
                    url: format!("{base}/p/{project}/features/{}", f.key),
                })
                .collect();
            (t.clone(), Yours { features, more })
        })
        .collect()
}

/// The digest `md` as each recipient of `to` gets it: `(recipients, body)`
/// per email. Those who own nothing share the digest unchanged; each of
/// the others gets a copy that opens with their features. `news` holds
/// what each owns, per project name.
#[must_use]
pub fn copies(
    to: &[String],
    md: &str,
    news: &[(String, BTreeMap<String, Yours>)],
) -> Vec<(Vec<String>, String)> {
    let mut rest: Vec<String> = Vec::new();
    let mut out: Vec<(Vec<String>, String)> = Vec::new();
    for t in to {
        let mut lines = String::new();
        for (project, by) in news {
            let Some(y) = by.get(t) else { continue };
            let of = if news.len() > 1 {
                format!(" ({project})")
            } else {
                String::new()
            };
            for f in &y.features {
                let mut said = vec![
                    f.health
                        .clone()
                        .unwrap_or_else(|| "Its health could not be read right now.".to_owned()),
                ];
                said.extend(f.week.iter().cloned());
                lines.push_str(&format!(
                    "- **{}**{of}: {} {}\n",
                    f.name,
                    said.join(" "),
                    f.url
                ));
            }
            if y.more > 0 {
                lines.push_str(&format!("- and {} more{of}: see the Handbook\n", y.more));
            }
        }
        if lines.is_empty() {
            rest.push(t.clone());
        } else if !out.iter().any(|(done, _)| done.contains(t)) {
            let (title, body) = md.split_once('\n').unwrap_or((md, ""));
            out.push((
                vec![t.clone()],
                format!("{title}\n\n## Your features\n\n{lines}{body}"),
            ));
        }
    }
    if !rest.is_empty() {
        out.insert(0, (rest, md.to_owned()));
    }
    out
}

/// The feature key an incident is about: the subject of an alert rule on a
/// feature, or the feature a goal's guardrail measures.
fn feature_of(host: &impl Host, project: &str, incident: &str) -> Option<String> {
    if let Some(rest) = incident.strip_prefix("guardrail:") {
        // `guardrail:<goal>:<kpi>`, the KPI as `success:<feature>`.
        let (_, kpi) = rest.split_once(':')?;
        return kpi.split_once(':').map(|(_, key)| key.to_owned());
    }
    crate::rules::pass::feature(host.meta(), project, incident)
}

/// What an alert adds when it is about a feature someone of the team owns:
/// `Feature: Checkout (owner: Ana Lima)`, on its own line. Empty
/// otherwise. Never an email address.
pub(crate) async fn line<H: Host>(host: &H, project: &str, incident: &str) -> String {
    let Some(key) = feature_of(host, project, incident) else {
        return String::new();
    };
    let Some((map, _)) = host.feature_map(project).await else {
        return String::new();
    };
    let users = host.meta().users().unwrap_or_default();
    map.current_key(&key)
        .and_then(|k| map.features.iter().find(|f| f.key == k))
        .and_then(|f| Some((f, owner(f, &users, project)?)))
        .map(|(f, u)| {
            format!(
                "\nFeature: {} (owner: {})",
                one_line(&f.name, MAX_NAME),
                one_line(&display(u), MAX_NAME)
            )
        })
        .unwrap_or_default()
}

#[cfg(test)]
mod tests;
