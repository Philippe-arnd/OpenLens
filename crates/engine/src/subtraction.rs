//! The subtraction review (#1082, D-176): what each feature costs against
//! what it gives, so the features to retire or simplify come first.
//!
//! - **Effort:** the releases of the environment deployed in the last
//!   [`EFFORT_DAYS`] days whose changed files were matched to features
//!   (D-093, D-095): per feature, the releases that changed its code and
//!   the files they changed. A file changed by several pull requests of
//!   one release counts once. Unknown, and why, without a GitHub link, a
//!   release or a match, and for a feature without `paths`.
//! - **Value:** map health's numbers (the last 30 days, and the 30
//!   before): uses, users and success; the accounts that used it, the
//!   revenue its success event carried, and whether the board's cards
//!   call it a stick driver.
//! - **Verdicts:** `retire` for a feature map health calls dead (unused in
//!   30 days when its cadence and stage say it should be used, D-172),
//!   the ones releases still changed first; `simplify` for a feature among
//!   the third most changed, by [`MIN_RELEASES`] releases or more, used by
//!   under [`LOW_SHARE`] of the active users, and neither a stick driver
//!   nor earning revenue; `retiring` for a feature already retiring;
//!   `not_judged` for a beta feature, a feature added in the last
//!   [`NEW_DAYS`] days, and every feature of a solo audience; `keep` else.
//!
//! Retiring is a measured change: `stage: retiring` in the map, and the
//! flag `retire-<key>` (on: hidden) rolled out to a share of users. A
//! ticket naming the flag is read on the flag's sessions against the
//! others ([`crate::commands::tickets::Measure`]), with the retiring
//! feature left out of task completion on both sides. No commit author is read or shown.

use std::collections::{HashMap, HashSet};

use chrono::{DateTime, Utc};
use openlens_featuremap::{Feature, FeatureMap};
use serde::Serialize;

use crate::commands::Host;
use crate::maphealth::{FeatureHealth, MapHealth};
use crate::{Filters, Insight, Result, int, text};

/// Days of releases read for the effort: the two 30-day periods map
/// health reads.
pub const EFFORT_DAYS: i64 = 60;
/// Days the value is read over (map health's own).
pub const VALUE_DAYS: i64 = 30;
/// Below this share of the active users, a feature changed often is a
/// candidate to simplify.
pub const LOW_SHARE: f64 = 0.1;
/// Releases that must have changed a feature for it to count as costly.
pub const MIN_RELEASES: i64 = 2;
/// Active users from which a share of them is judged (map health's
/// minimum).
pub const MIN_ACTIVE: i64 = 20;
/// A feature added to the map more recently is too new to judge.
pub const NEW_DAYS: i64 = 30;
/// The prefix of the flag that hides a feature being retired.
pub const RETIRE_PREFIX: &str = "retire-";

/// The flag that hides feature `key` while it is retired.
#[must_use]
pub fn retire_flag(key: &str) -> String {
    format!("{RETIRE_PREFIX}{key}")
}

/// The feature a retirement flag hides, when `flag` is one.
#[must_use]
pub fn retired_by(flag: &str) -> Option<&str> {
    flag.strip_prefix(RETIRE_PREFIX).filter(|k| !k.is_empty())
}

/// What a feature cost over the window.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize)]
pub struct Effort {
    /// Releases that changed its code.
    pub releases: i64,
    /// Changed files that match its `paths`, summed over those releases.
    pub files: i64,
}

/// The releases of the window, as matched to features.
#[derive(Debug, Clone, Default)]
pub struct Releases {
    /// A GitHub repository is linked: the changed files are read there.
    pub linked: bool,
    /// Releases of the environment deployed in the window.
    pub deployed: i64,
    /// The releases matched to features with code paths: each one's
    /// features (keys of the map matched with) and their changed files.
    pub matched: Vec<Vec<(String, i64)>>,
    /// Why the newest release not matched is not, when none is.
    pub unmatched: Option<String>,
}

/// How to retire a feature as a measured change.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct RetirePlan {
    /// The flag that hides it, on for a share of users first.
    pub flag: String,
    /// The map change.
    pub yaml: String,
    /// The steps, in order.
    pub steps: Vec<String>,
}

/// One feature's cost and value, and the verdict.
#[derive(Debug, Clone, Serialize)]
pub struct FeatureCost {
    /// Key.
    pub key: String,
    /// Name.
    pub name: String,
    /// Its stage in the map, when not live.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub stage: Option<String>,
    /// `retire`, `simplify`, `retiring`, `keep` or `not_judged`.
    pub verdict: &'static str,
    /// Why, in one sentence.
    pub why: String,
    /// What it cost; none when it is not known.
    pub effort: Option<Effort>,
    /// Why its effort is not known.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub effort_unknown: Option<String>,
    /// Events, last 30 days.
    pub uses: i64,
    /// Users, last 30 days.
    pub users: i64,
    /// Users who reached its success event, last 30 days.
    pub success_users: i64,
    /// Events, the 30 days before.
    pub prev_uses: i64,
    /// Share of the active users who used it (none under [`MIN_ACTIVE`]
    /// active users).
    pub users_share: Option<f64>,
    /// Accounts that used it in 30 days (none when the app sends no
    /// account).
    pub accounts: Option<i64>,
    /// Revenue its success event carried in 30 days: (currency, total).
    pub revenue: Vec<(String, f64)>,
    /// Whether the board's cards call it a stick driver (none: the board
    /// could not be read).
    pub stick_driver: Option<bool>,
    /// How to retire it, for a candidate to retire or simplify (none when
    /// its key is too long for a flag key).
    #[serde(skip_serializing_if = "Option::is_none")]
    pub retire: Option<RetirePlan>,
}

impl FeatureCost {
    /// The numbers behind its verdict, one line each.
    #[must_use]
    pub fn evidence(&self) -> Vec<String> {
        let mut out = vec![format!(
            "{} events by {} users in {VALUE_DAYS} days ({} the {VALUE_DAYS} days before), {} reached its success",
            self.uses, self.users, self.prev_uses, self.success_users
        )];
        match (&self.effort, &self.effort_unknown) {
            (Some(e), _) => out.push(format!(
                "{} releases changed {} of its files in {EFFORT_DAYS} days",
                e.releases, e.files
            )),
            (None, Some(why)) => out.push(format!("Effort not known: {why}")),
            (None, None) => {}
        }
        if let Some(a) = self.accounts {
            out.push(format!("{a} accounts used it in {VALUE_DAYS} days"));
        }
        for (currency, total) in &self.revenue {
            out.push(format!(
                "{total:.2} {currency} of revenue on its success event in {VALUE_DAYS} days"
            ));
        }
        if self.stick_driver == Some(true) {
            out.push("The board calls it a stick driver".to_owned());
        }
        out
    }
}

/// The subtraction review of one environment.
#[derive(Debug, Clone, Default, Serialize)]
pub struct Subtraction {
    /// The environment read.
    pub environment: String,
    /// Solo or normal (D-160): a solo audience gets no candidate.
    pub audience: crate::audience::Audience,
    /// What limits the review, in plain words.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub note: Option<String>,
    /// Days of releases the effort is read over.
    pub effort_days: i64,
    /// Days the value is read over.
    pub value_days: i64,
    /// Releases of the environment deployed in the window.
    pub releases: i64,
    /// Of them, matched to features with code paths.
    pub releases_matched: i64,
    /// Why no feature's effort is known, when none is.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub effort_unknown: Option<String>,
    /// Distinct users in 30 days (D-150).
    pub active_users: i64,
    /// Features to retire or simplify.
    pub candidates: usize,
    /// Every feature: the candidates first, the most worth removing
    /// first, then the others in map order.
    pub features: Vec<FeatureCost>,
}

impl Subtraction {
    /// The board's card (at most one): the feature nobody used that
    /// releases still changed the most. It ranks below every other card,
    /// so it never outranks a regression.
    #[must_use]
    pub fn card(&self) -> Option<Insight> {
        let x = self
            .features
            .iter()
            .find(|x| x.verdict == "retire" && x.effort.is_some_and(|e| e.releases > 0))?;
        let e = x.effort?;
        Some(Insight {
            kind: "subtraction",
            title: format!(
                "Nobody used {} in {VALUE_DAYS} days, yet {} {} changed it",
                x.name,
                e.releases,
                if e.releases == 1 {
                    "release"
                } else {
                    "releases"
                }
            ),
            evidence: format!(
                "{} changed files in {EFFORT_DAYS} days; 0 uses in {VALUE_DAYS} days, {} the {VALUE_DAYS} days before",
                e.files, x.prev_uses
            ),
            next_step: format!(
                "Retire it as a measured change: `stage: retiring` and the flag `{}` on for a share of users. Your agent drafts the ticket (`ticket_draft`, kind `retire`) and OpenLens measures it.",
                retire_flag(&x.key)
            ),
            score: 0.0,
            subject: x.key.clone(),
            figure: None,
            app_outcomes: Vec::new(),
            sessions: Vec::new(),
        })
    }
}

/// What the review reads beyond map health.
#[derive(Debug, Clone, Default)]
pub struct Value {
    /// Distinct users in 30 days.
    pub active_users: i64,
    /// Accounts per feature in 30 days; empty when the app sends none.
    pub accounts: HashMap<String, i64>,
    /// (feature, currency, total) of the success events' revenue.
    pub revenue: Vec<(String, String, f64)>,
    /// The features the board's cards call stick drivers; none when the
    /// board could not be read.
    pub stick_drivers: Option<HashSet<String>>,
    /// Days since each recently added feature appeared in the map.
    pub added_days: HashMap<String, i64>,
}

/// The keys `f` had in the releases' maps: its own and its former ones.
fn keys_of(f: &Feature) -> Vec<&str> {
    std::iter::once(f.key.as_str())
        .chain(f.renamed_from.iter().map(String::as_str))
        .collect()
}

/// The effort of `f` over the matched releases.
fn effort_of(f: &Feature, r: &Releases) -> Effort {
    let keys = keys_of(f);
    let mut e = Effort::default();
    for features in &r.matched {
        let files: i64 = features
            .iter()
            .filter(|(k, _)| keys.contains(&k.as_str()))
            .map(|(_, n)| *n)
            .sum();
        if features.iter().any(|(k, _)| keys.contains(&k.as_str())) {
            e.releases += 1;
            e.files += files;
        }
    }
    e
}

/// Why no feature's effort is known, when none is.
fn effort_unknown(r: &Releases, env: &str) -> Option<String> {
    if !r.linked {
        return Some("no GitHub repository is linked, so the files each release changed are not read: link the app's repository in the project's settings".to_owned());
    }
    if r.deployed == 0 {
        return Some(format!(
            "no release of `{env}` was recorded in {EFFORT_DAYS} days: record each deploy with `openlens-cli release` or the deploy hook"
        ));
    }
    if r.matched.is_empty() {
        return Some(format!(
            "none of the {} releases of the last {EFFORT_DAYS} days is matched to features yet: {}",
            r.deployed,
            r.unmatched
                .as_deref()
                .unwrap_or("their changed files are read from GitHub and matched every hour")
        ));
    }
    None
}

/// The review (pure): `m` the map, `h` its health over 30 days, `r` the
/// releases of the window, `v` the value read beyond map health.
#[must_use]
pub fn review(m: &FeatureMap, h: &MapHealth, r: &Releases, v: &Value, env: &str) -> Subtraction {
    let unknown = effort_unknown(r, env);
    let solo = h.audience.is_solo();
    let rows: HashMap<&str, &FeatureHealth> =
        h.features.iter().map(|x| (x.key.as_str(), x)).collect();
    // The third most changed features: the files of the one at that rank.
    let mut changed: Vec<i64> = m
        .features
        .iter()
        .filter(|f| unknown.is_none() && !f.paths.is_empty())
        .map(|f| effort_of(f, r).files)
        .filter(|n| *n > 0)
        .collect();
    changed.sort_unstable_by_key(|&n| std::cmp::Reverse(n));
    let top_third = changed
        .get(changed.len().div_ceil(3).saturating_sub(1))
        .copied();
    let mut out: Vec<FeatureCost> = m
        .features
        .iter()
        .map(|f| {
            let row = rows.get(f.key.as_str()).copied();
            let (effort, effort_unknown) = match (&unknown, f.paths.is_empty()) {
                (Some(why), _) => (None, Some(why.clone())),
                (None, true) => (
                    None,
                    Some("it declares no `paths`, so the files releases changed are not matched to it".to_owned()),
                ),
                (None, false) => (Some(effort_of(f, r)), None),
            };
            let num = |g: fn(&FeatureHealth) -> i64| row.map_or(0, g);
            let users = num(|x| x.users);
            let mut x = FeatureCost {
                key: f.key.clone(),
                name: f.name.clone(),
                stage: f.stage.clone(),
                verdict: "keep",
                why: String::new(),
                effort,
                effort_unknown,
                uses: num(|x| x.uses),
                users,
                success_users: num(|x| x.success_users),
                prev_uses: num(|x| x.prev_uses),
                users_share: if v.active_users >= MIN_ACTIVE {
                    Some(users as f64 / v.active_users as f64)
                } else {
                    None
                },
                accounts: if v.accounts.is_empty() {
                    None
                } else {
                    Some(v.accounts.get(&f.key).copied().unwrap_or(0))
                },
                revenue: v
                    .revenue
                    .iter()
                    .filter(|(k, _, total)| *k == f.key && *total > 0.0)
                    .map(|(_, c, total)| (c.clone(), *total))
                    .collect(),
                stick_driver: v.stick_drivers.as_ref().map(|s| s.contains(&f.key)),
                retire: None,
            };
            (x.verdict, x.why) = verdict(f, &x, row.map(|r| r.status), v, solo, top_third);
            if matches!(x.verdict, "retire" | "simplify") {
                x.retire = plan(f);
            }
            x
        })
        .collect();
    // Candidates first: those releases still changed (the most files
    // first), then the other unused ones, then the costly ones.
    let rank = |x: &FeatureCost| -> (u8, i64, i64) {
        let e = x.effort.unwrap_or_default();
        match x.verdict {
            "retire" if e.releases > 0 => (0, -e.files, -e.releases),
            "retire" => (1, 0, 0),
            "simplify" => (2, -e.files, -e.releases),
            _ => (3, 0, 0),
        }
    };
    out.sort_by_key(rank);
    let candidates = out
        .iter()
        .filter(|x| matches!(x.verdict, "retire" | "simplify"))
        .count();
    let note = if solo {
        Some("A solo audience: not enough people to judge what a feature is worth, so no feature is a candidate.".to_owned())
    } else if v.active_users < MIN_ACTIVE {
        Some(format!(
            "Fewer than {MIN_ACTIVE} active users in {VALUE_DAYS} days: only unused features are judged, not the share of users a feature reaches."
        ))
    } else {
        None
    };
    Subtraction {
        environment: env.to_owned(),
        audience: h.audience,
        note,
        effort_days: EFFORT_DAYS,
        value_days: VALUE_DAYS,
        releases: r.deployed,
        releases_matched: r.matched.len() as i64,
        effort_unknown: unknown,
        active_users: v.active_users,
        candidates,
        features: out,
    }
}

/// The verdict on `f` and why (pure).
fn verdict(
    f: &Feature,
    x: &FeatureCost,
    status: Option<&str>,
    v: &Value,
    solo: bool,
    top_third: Option<i64>,
) -> (&'static str, String) {
    let changed = |e: &Effort| {
        format!(
            "{} {} changed {} of its files in {EFFORT_DAYS} days",
            e.releases,
            if e.releases == 1 {
                "release"
            } else {
                "releases"
            },
            e.files
        )
    };
    match f.stage.as_deref() {
        Some("retiring") => {
            return (
                "retiring",
                "Already retiring: `measure_ticket` says what hiding it changed.".to_owned(),
            );
        }
        Some("beta") => {
            return (
                "not_judged",
                "In beta: it is being tried, not judged.".to_owned(),
            );
        }
        _ => {}
    }
    if solo {
        return (
            "not_judged",
            "A solo audience: not enough people to judge it.".to_owned(),
        );
    }
    if let Some(d) = v.added_days.get(&f.key) {
        return (
            "not_judged",
            format!("Added to the map {d} days ago: too new to judge."),
        );
    }
    match status {
        Some("dead") => {
            let mut why = format!(
                "Nobody used it in {VALUE_DAYS} days ({} events the {VALUE_DAYS} days before)",
                x.prev_uses
            );
            match x.effort {
                Some(e) if e.releases > 0 => why.push_str(&format!(", yet {}.", changed(&e))),
                Some(_) => why.push_str(", and no release changed it."),
                None => why.push('.'),
            }
            return ("retire", why);
        }
        Some("quiet") => {
            return (
                "keep",
                "Not used in 30 days, which its cadence or stage allows.".to_owned(),
            );
        }
        _ => {}
    }
    let costly = x.effort.filter(|e| {
        e.releases >= MIN_RELEASES && top_third.is_some_and(|t| e.files >= t && e.files > 0)
    });
    if let (Some(e), Some(share)) = (costly, x.users_share)
        && share < LOW_SHARE
        && x.stick_driver != Some(true)
        && x.revenue.is_empty()
    {
        return (
            "simplify",
            format!(
                "{}, among the most changed, but only {:.0}% of the active users used it in {VALUE_DAYS} days, and it is no stick driver and earns no revenue.",
                changed(&e),
                share * 100.0
            ),
        );
    }
    ("keep", "What it gives is worth what it costs.".to_owned())
}

/// How to retire `f` as a measured change; none when its key is too long
/// for a flag key.
fn plan(f: &Feature) -> Option<RetirePlan> {
    let flag = retire_flag(&f.key);
    crate::insights::valid_flag(&flag).then(|| RetirePlan {
        yaml: format!("- key: {}\n  stage: retiring", f.key),
        steps: vec![
            format!("Set `stage: retiring` on `{}` in the map, and push it.", f.key),
            format!("Create the flag `{flag}`, off, and hide the feature in the code when it is on."),
            format!("Turn `{flag}` on for a share of users (for example 20%), and record a ticket that names the flag (`ticket_draft` with kind `retire`)."),
            "Measure the ticket when you want (`measure_ticket`): task completion (without this feature) and sessions with errors, on the flag's cohorts. Retention and feedback are not measured: read what users say too.".to_owned(),
            format!("When the numbers are enough for you to say that nothing got worse, record it as a finding on the ticket, turn `{flag}` on for everyone, then remove the feature, its code and the flag."),
        ],
        flag,
    })
}

/// Read the review of `env` for map `m` (version `version`): map health,
/// the releases of the window, accounts, revenue and the board's stick
/// drivers. The board and the revenue are read as their pages read them;
/// when one cannot be read its part is left unknown.
///
/// # Errors
/// When map health or a query fails.
pub async fn read<H: Host>(
    host: &H,
    project: &str,
    env: &str,
    m: &FeatureMap,
    version: i64,
) -> Result<Subtraction> {
    let f = Filters {
        environment: env.to_owned(),
        ..Filters::default()
    };
    let q = host.query();
    let now = Utc::now();
    let health = crate::map_health_in(q, project, m, Some(version), &f).await?;
    let (value, board, revenue) = futures::join!(
        value(host, project, m, &f),
        host.board(project, &f, Some((m, version))),
        crate::revenue::revenue(q, project, Some(m), &f)
    );
    let mut v = value?;
    v.stick_drivers = board.ok().map(|b| {
        b.insights
            .iter()
            .filter(|c| c.kind == "stick_driver")
            .map(|c| c.subject.clone())
            .collect()
    });
    v.revenue = revenue
        .ok()
        .flatten()
        .map(|r| r.by_feature)
        .unwrap_or_default();
    v.added_days = added(&crate::inforce::history(host.meta(), project), m, now);
    let r = releases(host, project, env, now);
    Ok(review(m, &health, &r, &v, env))
}

/// Active users and accounts per feature over 30 days.
async fn value<H: Host>(host: &H, project: &str, m: &FeatureMap, f: &Filters) -> Result<Value> {
    let q = &host.query().with_params(&f.params()?);
    let w = f.clause(VALUE_DAYS)?;
    let src = crate::source(Some(m));
    let active = format!("SELECT {} AS n FROM events WHERE {w}", crate::USERS);
    let accounts = format!(
        "SELECT feature, count(DISTINCT account) AS n FROM {src} WHERE {w} \
         AND feature IS NOT NULL AND account IS NOT NULL GROUP BY feature"
    );
    let (a, b) = futures::join!(q.sql(project, &active), q.sql(project, &accounts));
    Ok(Value {
        active_users: a?.rows.first().map_or(0, |r| int(r, "n")),
        accounts: b?
            .rows
            .iter()
            .filter_map(|r| Some((text(r, "feature")?, int(r, "n"))))
            .collect(),
        ..Value::default()
    })
}

/// Days since each feature of `m` appeared in the map, for those added
/// in the last [`NEW_DAYS`] days: known only when an older stored version
/// lacks it (under any of its keys).
#[must_use]
pub fn added(
    versions: &[crate::inforce::MapAt],
    m: &FeatureMap,
    now: DateTime<Utc>,
) -> HashMap<String, i64> {
    let mut sorted: Vec<&crate::inforce::MapAt> = versions.iter().collect();
    sorted.sort_by_key(|v| v.version);
    let mut out = HashMap::new();
    for f in &m.features {
        let keys = keys_of(f);
        // The first version with it, after one without it.
        let Some(i) = sorted.iter().position(|v| {
            v.map
                .features
                .iter()
                .any(|x| keys.contains(&x.key.as_str()))
        }) else {
            continue;
        };
        if i == 0 {
            continue;
        }
        let days = (now - sorted[i].saved).num_days();
        if days < NEW_DAYS {
            out.insert(f.key.clone(), days.max(0));
        }
    }
    out
}

/// The releases of `env` deployed in the last [`EFFORT_DAYS`] days, as
/// matched to features (metadata only, no query).
fn releases<H: Host>(host: &H, project: &str, env: &str, now: DateTime<Utc>) -> Releases {
    let meta = host.meta();
    let since = now.timestamp() - EFFORT_DAYS * 86_400;
    let mut names: Vec<String> = Vec::new();
    for d in meta.deploys(project, since).unwrap_or_default() {
        if d.environment != env {
            continue;
        }
        if let Some(r) = d.release.filter(|r| !names.contains(r)) {
            names.push(r);
        }
    }
    let mut out = Releases {
        linked: host.github(project).is_some(),
        deployed: names.len() as i64,
        ..Releases::default()
    };
    // Newest first, so the reason given is the latest release's.
    for name in names.iter().rev() {
        match meta.release_features(project, env, name) {
            Ok(Some(a)) if a.map_version.is_some() && a.features_with_paths > 0 => {
                out.matched.push(a.features);
            }
            Ok(Some(a)) if a.map_version.is_none() => {
                out.unmatched.get_or_insert_with(|| {
                    "no feature map was saved when they came out".to_owned()
                });
            }
            Ok(Some(_)) => {
                out.unmatched.get_or_insert_with(|| {
                    "the map in force for them declares no `paths`: have the app's agents add them".to_owned()
                });
            }
            Ok(None) | Err(_) => {
                out.unmatched.get_or_insert_with(|| {
                    "their changed files are read from GitHub and matched every hour".to_owned()
                });
            }
        }
    }
    out
}

#[cfg(test)]
mod tests;
